// Writes a release's version into the files that carry it: Cargo.toml and Cargo.lock.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/** The workspace version, which every crate inherits. */
export function currentVersion(root) {
  return readFileSync(join(root, "Cargo.toml"), "utf8").match(/^version = "([^"]+)"/m)[1];
}

/** Sets the version and returns the files it wrote. None when it is already set. */
export function setVersion(root, next) {
  const old = currentVersion(root);
  if (old === next) return [];
  const line = `version = "${old}"`;
  const edit = (file, change) => {
    const path = join(root, file);
    const before = readFileSync(path, "utf8");
    const after = change(before);
    if (after === before) throw new Error(`${file}: no ${old} version to replace`);
    writeFileSync(path, after);
    return file;
  };
  return [
    // The first one is the workspace's own. Dependencies are written inline.
    edit("Cargo.toml", (text) => text.replace(new RegExp(`^${line}$`, "m"), `version = "${next}"`)),
    // Only our own crates: a dependency from a registry can share the number.
    edit("Cargo.lock", (text) =>
      text
        .split("\n\n")
        .map((block) =>
          /^name = "kitban-/m.test(block) && !/^source = /m.test(block) ? block.replace(line, `version = "${next}"`) : block,
        )
        .join("\n\n"),
    ),
  ];
}
