import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { baseline, belongs, commitVersion, issues, lastTag, mergedRelease, nextPatch, ownCommits, planProblems, problems, pullRequests } from "./cut-steps.mjs";

/** A repository at 0.1.0, tagged, with `origin/main` at the tag. */
function repo(t, { tagged = true } = {}) {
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
  if (tagged) git("tag", "v0.1.0");
  const commit = (message) => {
    git("commit", "-q", "--allow-empty", "-m", message);
    return git("rev-parse", "HEAD");
  };
  const mainIs = (ref) => git("update-ref", "refs/remotes/origin/main", ref);
  mainIs("HEAD");
  return { root, git, commit, mainIs };
}

test("a release branch that has everything on main can be released", (t) => {
  const { git, commit } = repo(t);
  git("checkout", "-q", "-b", "release/0.2");
  commit("feat: a");
  assert.deepEqual(problems(git, "release/0.2"), []);
});

test("a release branch behind main is refused", (t) => {
  const { git, commit, mainIs } = repo(t);
  commit("fix: only on main");
  mainIs("HEAD");
  git("checkout", "-q", "-b", "release/0.2", "v0.1.0");
  commit("feat: a");
  assert.match(problems(git, "release/0.2").join(), /does not have everything on main/);
});

test("a release branch without the last release is refused", (t) => {
  const { git, commit } = repo(t);
  git("checkout", "-q", "-b", "release/0.2");
  commit("feat: a");
  git("checkout", "-q", "main");
  commit("chore(release): 0.1.1");
  git("tag", "v0.1.1");
  git("checkout", "-q", "release/0.2");
  assert.match(problems(git, "release/0.2").join(), /v0\.1\.1 is not in release\/0\.2 yet/);
});

test("only an open release branch is released", (t) => {
  const { git } = repo(t);
  for (const branch of ["main", "feat/x", "release/v0.2.0", "release/next", "release/0.2.1"]) {
    assert.match(problems(git, branch).join(), /open release\/X\.Y branch/);
  }
});

test("a version belongs to the branch named for it", () => {
  assert.ok(belongs("0.1.0", "release/0.1"));
  assert.ok(belongs("0.1.12", "release/0.1"));
  assert.ok(!belongs("0.2.0", "release/0.1"));
  assert.ok(!belongs("0.10.0", "release/0.1"));
  assert.ok(!belongs("1.0.0", "release/0.1"));
});

test("before the first release, versions count from the first commit", (t) => {
  const { git, commit } = repo(t, { tagged: false });
  const first = git("rev-parse", "HEAD");
  commit("feat: a");
  assert.equal(lastTag(git), undefined);
  assert.ok(baseline(git));
  assert.equal(git("rev-parse", "v0.0.0"), first);
  assert.ok(!baseline(git));
});

test("a release is left alone by the baseline", (t) => {
  const { git } = repo(t);
  assert.ok(!baseline(git));
  assert.equal(git("tag", "--list"), "v0.1.0");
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

test("a version the files already carry still gets its own commit", (t) => {
  const { root, git, commit } = repo(t, { tagged: false });
  const parent = commit("feat: a");
  const sha = commitVersion(git, root, "0.1.0");
  assert.notEqual(sha, parent);
  assert.equal(git("rev-parse", `${sha}^`), parent);
  assert.equal(git("diff", "--name-only", parent, sha), "");
});

test("what landed on the branch and on main counts, not commits inside a pull request", (t) => {
  const { git, commit, mainIs } = repo(t);
  const hotfix = commit("fix: on main");
  mainIs("HEAD");
  git("checkout", "-q", "-b", "pr", "v0.1.0");
  const inner = commit("feat: inner");
  git("checkout", "-q", "-b", "release/0.2", "v0.1.0");
  git("merge", "-q", "--no-ff", "-m", "feat: a (#2)", "pr");
  const merged = git("rev-parse", "HEAD");
  git("merge", "-q", "--no-ff", "-m", "chore: merge main into release/0.2", hotfix);
  const own = ownCommits(git, "v0.1.0");
  assert.ok(own.has(hotfix) && own.has(merged));
  assert.ok(!own.has(inner));
  // Before the first release there is no tag to count from, and everything counts.
  const all = ownCommits(git, undefined);
  assert.ok(all.has(git("rev-parse", "v0.1.0")) && all.has(inner));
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

test("issues are read from the Part of lines, once each", () => {
  assert.deepEqual(issues(["## Why\n\nPart of #31\n", "part of #7 and Part of #31.", null, "Closes #9, see #10"]), [7, 31]);
});

test("next patch", () => assert.equal(nextPatch("0.3.9"), "0.3.10"));

test("a merged pull request that is not a release does not count as one", () => {
  const moved = { number: 14, title: "chore: move Kitban to the shared release process", merged_at: "2026-12-24T01:31:14Z" };
  assert.equal(mergedRelease([moved], "0.1.0"), undefined);
  assert.equal(mergedRelease([], "0.1.0"), undefined);
});

test("a merged release pull request is found, also next to one that is not a release", () => {
  const moved = { number: 14, title: "chore: move Kitban to the shared release process", merged_at: "2026-12-24T01:31:14Z" };
  const release = { number: 50, title: "chore(release): 0.1.0", merged_at: "2026-12-25T00:00:00Z" };
  assert.equal(mergedRelease([moved, release], "0.1.0"), release);
  assert.equal(mergedRelease([release], "0.1.1"), undefined);
});

test("a release pull request closed without a merge does not count", () => {
  const closed = { number: 50, title: "chore(release): 0.1.0", merged_at: null };
  assert.equal(mergedRelease([closed], "0.1.0"), undefined);
});

test("a plan is checked before it is used", () => {
  const plan = { version: "0.2.0", base: "abc", closes: [7, 31] };
  assert.deepEqual(planProblems(plan, "abc"), []);
  assert.deepEqual(planProblems({ ...plan, closes: [] }, "abc"), []);
  for (const version of ["0.2", "v0.2.0", "0.2.0-beta.1", "0.2.0; rm -rf /", "01.2.0", 2, undefined]) {
    assert.match(planProblems({ ...plan, version }, "abc").join(), /no version of the form/);
  }
  for (const closes of [undefined, "7", [0], [-1], ["7"], [1.5], [7, "31\nCloses #1"]]) {
    assert.match(planProblems({ ...plan, closes }, "abc").join(), /not a list of numbers/);
  }
  assert.match(planProblems(plan, "def").join(), /branch moved/);
  assert.equal(planProblems(undefined, "abc").length, 3);
});
