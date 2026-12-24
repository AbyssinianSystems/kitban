// The release notes, as a semantic-release plugin. plan.mjs loads it.
import { execFileSync } from "node:child_process";
import { generateNotes as writeNotes } from "@semantic-release/release-notes-generator";
import { ownCommits } from "./cut-steps.mjs";

export async function generateNotes(config, context) {
  const { cwd, env, lastRelease, commits } = context;
  const git = (...args) => execFileSync("git", args, { cwd, env, encoding: "utf8" }).trim();
  const own = ownCommits(git, lastRelease.gitHead);
  // A breaking change is listed wherever it sits: the notes must say when one does.
  const breaking = /^\w+(\([^)]*\))?!:|^BREAKING[ -]CHANGE:/m;
  const listed = commits.filter((c) => own.has(c.hash) || breaking.test(c.message));
  // plan.mjs points semantic-release at a copy on this machine. The links go to GitHub.
  const options = { ...context.options, repositoryUrl: `https://github.com/${env.GITHUB_REPOSITORY}` };
  return writeNotes({ preset: "conventionalcommits", ...config }, { ...context, options, commits: listed });
}
