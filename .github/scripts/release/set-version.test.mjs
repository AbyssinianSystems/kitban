import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { currentVersion, setVersion } from "./set-version.mjs";

const TOML = '[workspace.package]\nversion = "0.1.0"\n\n[workspace.dependencies]\nother = { version = "0.1.0" }\n';
const LOCK = [
  '[[package]]\nname = "kitban-app"\nversion = "0.1.0"\ndependencies = [\n "other",\n]',
  '[[package]]\nname = "kitban-core"\nversion = "0.1.0"',
  '[[package]]\nname = "other"\nversion = "0.1.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n',
].join("\n\n");

function files(t) {
  const root = mkdtempSync(join(tmpdir(), "kitban-version-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  writeFileSync(join(root, "Cargo.toml"), TOML);
  writeFileSync(join(root, "Cargo.lock"), LOCK);
  return root;
}

test("sets the workspace version and our crates in the lock file, and no dependency", (t) => {
  const root = files(t);
  assert.deepEqual(setVersion(root, "0.2.0"), ["Cargo.toml", "Cargo.lock"]);
  assert.equal(currentVersion(root), "0.2.0");
  assert.equal(readFileSync(join(root, "Cargo.toml"), "utf8"), TOML.replace('version = "0.1.0"', 'version = "0.2.0"'));
  const lock = readFileSync(join(root, "Cargo.lock"), "utf8");
  assert.equal(lock.match(/version = "0\.2\.0"/g).length, 2);
  assert.match(lock, /name = "other"\nversion = "0\.1\.0"/);
});

test("writes nothing when the version is already set", (t) => {
  const root = files(t);
  assert.deepEqual(setVersion(root, "0.1.0"), []);
});

test("this repository's own files are in the shape it expects", () => {
  const root = new URL("../../../", import.meta.url);
  const version = readFileSync(new URL("Cargo.toml", root), "utf8").match(/^\[workspace\.package\]\nversion = "([^"]+)"/m)[1];
  const lock = readFileSync(new URL("Cargo.lock", root), "utf8").split("\n\n");
  const ours = lock.filter((block) => /^name = "kitban-/m.test(block));
  assert.equal(ours.length, 3);
  for (const block of ours) assert.ok(block.includes(`version = "${version}"`) && !/^source = /m.test(block));
});
