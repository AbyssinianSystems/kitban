import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("cut.mjs", import.meta.url));

/** Runs cut.mjs on release/0.2, made from v0.1.0, with a plan for `version`. */
function cut(t, { version = "0.2.0", mode = "release", moved = false } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "kitban-cut-run-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const [root, origin, plan] = ["tree", "origin.git", "plan"].map((name) => join(dir, name));
  for (const folder of [root, plan]) mkdirSync(folder);
  // A git hook can run this suite with GIT_DIR set, and CI sets GITHUB_OUTPUT.
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(GIT_|GITHUB_)/.test(k)));
  const git = (...args) => execFileSync("git", args, { cwd: root, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
  git("init", "-q", "--bare", origin);
  git("init", "-q", "-b", "main");
  git("config", "user.name", "t");
  git("config", "user.email", "t@example.com");
  git("config", "commit.gpgsign", "false");
  git("remote", "add", "origin", origin);
  writeFileSync(join(root, "Cargo.toml"), '[workspace.package]\nversion = "0.1.0"\n');
  writeFileSync(join(root, "Cargo.lock"), '[[package]]\nname = "kitban-app"\nversion = "0.1.0"\n');
  git("add", ".");
  git("commit", "-q", "-m", "chore(release): 0.1.0");
  git("tag", "v0.1.0");
  git("checkout", "-q", "-b", "release/0.2");
  git("commit", "-q", "--allow-empty", "-m", "feat: a (#2)");
  const base = git("rev-parse", "HEAD");
  if (moved) git("commit", "-q", "--allow-empty", "-m", "fix: b (#3)");
  git("push", "-q", "origin", "main", "release/0.2");
  const before = git("ls-remote", "--heads", "origin");

  writeFileSync(join(plan, "plan.json"), JSON.stringify({ version, base }));
  const { status, stdout, stderr } = spawnSync(process.execPath, [script, root, "release/0.2", mode, plan], {
    encoding: "utf8", env: { ...env, GITHUB_RUN_ID: "1" },
  });
  assert.equal(git("ls-remote", "--heads", "origin"), before, "no branch is touched");
  assert.equal(git("tag", "--list"), "v0.1.0", "nothing is tagged");
  const [pushed] = git("ls-remote", "origin", "refs/cut/1").split("\t");
  return { status, out: stdout + stderr, pushed, base, git };
}

test("the version commit is pushed outside the branches", (t) => {
  for (const mode of ["release", "dry-run"]) {
    const { status, out, pushed, base, git } = cut(t, { mode });
    assert.equal(status, 0, out);
    assert.match(out, new RegExp(`^sha=${pushed}\ntag=v0\\.2\\.0$`, "m"));
    assert.equal(git("rev-parse", `${pushed}^`), base);
  }
});

test("a version of another branch is refused", (t) => {
  const { status, out, pushed } = cut(t, { version: "0.3.0" });
  assert.equal(status, 1);
  assert.match(out, /v0\.3\.0 does not belong to release\/0\.2/);
  assert.equal(pushed, "");
});

test("a branch that moved after the plan is refused", (t) => {
  const { status, out, pushed } = cut(t, { moved: true });
  assert.equal(status, 1);
  assert.match(out, /branch moved/);
  assert.equal(pushed, "");
});
