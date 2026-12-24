import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("cut.mjs", import.meta.url));
// The workflow cuts on Linux, and the stand-in for gh is a shell script.
const skip = process.platform === "win32" && "needs a shell script named gh";

/**
 * Runs cut.mjs for 0.1.0 on release/0.1. `pulls` is what GitHub answers for
 * release/v0.1.0. `merged` puts the version commit on main with a merge commit
 * and no tag, then merges main back, as merge-main mode does.
 */
function cut(t, { pulls, merged = false }) {
  const dir = mkdtempSync(join(tmpdir(), "kitban-cut-run-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const root = join(dir, "tree");
  const origin = join(dir, "origin.git");
  const plan = join(dir, "plan");
  const bin = join(dir, "bin");
  for (const folder of [root, plan, bin]) mkdirSync(folder);
  // A git hook can run this suite with GIT_DIR set, and CI sets GITHUB_OUTPUT.
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^(GIT_|GITHUB_|RELEASE_TOKEN$)/.test(k)));
  const git = (...args) => execFileSync("git", args, { cwd: root, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
  git("init", "-q", "--bare", origin);
  git("init", "-q", "-b", "main");
  git("config", "user.name", "t");
  git("config", "user.email", "t@example.com");
  git("config", "commit.gpgsign", "false");
  git("remote", "add", "origin", origin);
  writeFileSync(join(root, "Cargo.toml"), '[workspace.package]\nversion = "0.1.0"\n');
  git("add", ".");
  git("commit", "-q", "-m", "chore: start");
  git("checkout", "-q", "-b", "release/0.1");
  git("commit", "-q", "--allow-empty", "-m", "feat: a (#2)");
  if (merged) {
    git("checkout", "-q", "-b", "release/v0.1.0");
    git("commit", "-q", "--allow-empty", "-m", "chore(release): 0.1.0");
    git("checkout", "-q", "main");
    git("merge", "-q", "--no-ff", "-m", "Merge pull request #50 from o/release/v0.1.0", "release/v0.1.0");
    git("checkout", "-q", "release/0.1");
    git("merge", "-q", "--no-ff", "-m", "chore: merge main into release/0.1", "main");
  }
  git("push", "-q", "origin", "main", "release/0.1");
  git("fetch", "-q", "origin");

  writeFileSync(join(plan, "plan.json"), JSON.stringify({ version: "0.1.0", base: git("rev-parse", "HEAD"), closes: [] }));
  writeFileSync(join(plan, "notes.md"), "notes\n");
  writeFileSync(join(dir, "pulls.json"), JSON.stringify(pulls));
  writeFileSync(join(bin, "gh"), `#!/bin/sh\ncat "$PULLS"\n`);
  chmodSync(join(bin, "gh"), 0o755);
  const { status, stdout, stderr } = spawnSync(process.execPath, [script, root, "release/0.1", "release", plan], {
    encoding: "utf8",
    env: { ...env, PATH: `${bin}${delimiter}${env.PATH}`, PULLS: join(dir, "pulls.json"), GITHUB_REPOSITORY: "o/r", GITHUB_RUN_ID: "1", RUNNER_TEMP: dir },
  });
  return { status, out: stdout + stderr, pushed: git("ls-remote", "origin", "refs/heads/release/v0.1.0") !== "" };
}

const pull = (number, title) => ({ number, title, merged_at: "2026-12-24T01:31:14Z" });

test("a merged pull request that is not a release does not stop a cut", { skip }, (t) => {
  const { status, out, pushed } = cut(t, { pulls: [pull(14, "chore: move Kitban to the shared release process")] });
  assert.equal(status, 0, out);
  assert.ok(pushed);
});

test("a merged release pull request with no tag stops a cut", { skip }, (t) => {
  const { status, out, pushed } = cut(t, { pulls: [pull(50, "chore(release): 0.1.0")], merged: true });
  assert.equal(status, 1);
  assert.match(out, /v0\.1\.0 is already merged as #50 and has no tag/);
  assert.ok(!pushed);
});

test("a release pull request that was renamed before its merge still stops a cut", { skip }, (t) => {
  const { status, out, pushed } = cut(t, { pulls: [pull(50, "chore(release): v0.1.0")], merged: true });
  assert.equal(status, 1);
  assert.match(out, /v0\.1\.0 is already merged in [0-9a-f]{7} and has no tag/);
  assert.ok(!pushed);
});
