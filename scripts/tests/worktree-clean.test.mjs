// scripts/worktree-clean.sh: a dry run never removes anything, and --yes
// removes only a worktree whose branch is merged with no open or
// closed-unmerged PR and whose tree has no uncommitted changes.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const script = join(repoRoot, "scripts", "worktree-clean.sh");
const tmpRoot = join(repoRoot, "target", "tmp");

const GH_STUB = `#!/usr/bin/env bash
branch=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --head) branch="$2"; shift ;;
  esac
  shift
done
[ -f "$GH_STUB_DIR/fail" ] && exit 4
file="$GH_STUB_DIR/\${branch//\\//_}.txt"
[ -n "$branch" ] && [ -f "$file" ] && cat "$file"
exit 0
`;

function fixture(t) {
  mkdirSync(tmpRoot, { recursive: true });
  const base = mkdtempSync(join(tmpRoot, "worktree-clean-"));
  const repo = join(base, "repo");
  const bin = join(base, "bin");
  const prs = join(base, "prs");
  mkdirSync(repo);
  mkdirSync(bin);
  mkdirSync(prs);
  writeFileSync(join(bin, "gh"), GH_STUB);
  chmodSync(join(bin, "gh"), 0o755);

  const env = {
    ...process.env,
    HOME: base,
    GIT_CONFIG_GLOBAL: join(base, "gitconfig"),
    GIT_CONFIG_SYSTEM: "/dev/null",
    GIT_AUTHOR_NAME: "Test",
    GIT_AUTHOR_EMAIL: "test@example.com",
    GIT_COMMITTER_NAME: "Test",
    GIT_COMMITTER_EMAIL: "test@example.com",
    GIT_TERMINAL_PROMPT: "0",
    PATH: `${bin}:${process.env.PATH ?? ""}`,
    GH_STUB_DIR: prs,
  };
  const git = (cwd, ...args) =>
    execFileSync("git", args, { cwd, encoding: "utf8", env }).trim();
  const write = (cwd, name, body) => writeFileSync(join(cwd, name), body);
  const run = (cwd, ...args) => {
    try {
      return {
        status: 0,
        out: execFileSync("bash", [script, "--root", repo, ...args], {
          cwd,
          encoding: "utf8",
          env,
          stdio: ["ignore", "pipe", "pipe"],
        }),
      };
    } catch (error) {
      return { status: error.status ?? 1, out: `${error.stdout ?? ""}${error.stderr ?? ""}` };
    }
  };

  git(repo, "init", "-q", "-b", "main");
  write(repo, "readme.md", "base\n");
  git(repo, "add", ".");
  git(repo, "commit", "-q", "-m", "base");
  git(repo, "update-ref", "refs/remotes/origin/main", "HEAD");

  const merged = (branch) => {
    git(repo, "merge", "-q", "--ff-only", branch);
    git(repo, "update-ref", "refs/remotes/origin/main", "main");
  };
  const addWorktree = (name, branch, from = "main") => {
    const path = join(base, name);
    git(repo, "worktree", "add", "-q", "-b", branch, path, from);
    return path;
  };
  const setPr = (branch, text) => writeFileSync(join(prs, `${branch.replaceAll("/", "_")}.txt`), text);
  const exists = (path) => {
    try {
      execFileSync("test", ["-d", path], { env });
      return true;
    } catch {
      return false;
    }
  };
  const branches = () => git(repo, "branch", "--format=%(refname:short)").split("\n");

  t.after(() => rmSync(base, { recursive: true, force: true }));
  return { base, repo, git, write, run, merged, addWorktree, setPr, exists, branches };
}

/** A clean branch with one commit on top of main. */
function commitOn(t, fixture, name, branch, body = "feature\n") {
  const path = fixture.addWorktree(name, branch);
  fixture.write(path, `${name}.txt`, body);
  fixture.git(path, "add", ".");
  fixture.git(path, "commit", "-q", "-m", `${branch} work`);
  return path;
}

test("a dry run lists a merged worktree and removes nothing", (t) => {
  const f = fixture(t);
  const path = commitOn(t, f, "wt-merged", "feat/merged");
  f.merged("feat/merged");

  const result = f.run(f.repo);

  assert.equal(result.status, 0, result.out);
  assert.match(result.out, /feat\/merged/);
  assert.match(result.out, /would remove/);
  assert.match(result.out, /Dry run: 1 would be removed/);
  assert.ok(f.exists(path), "the dry run must not remove the worktree");
  assert.ok(f.branches().includes("feat/merged"), "the dry run must keep the branch");
});

test("--yes removes a merged clean worktree and its local branch", (t) => {
  const f = fixture(t);
  const path = commitOn(t, f, "wt-merged", "feat/merged");
  f.merged("feat/merged");

  const result = f.run(f.repo, "--yes");

  assert.equal(result.status, 0, result.out);
  assert.ok(!f.exists(path), "the worktree is removed");
  assert.ok(!f.branches().includes("feat/merged"), "the local branch is deleted");
  assert.ok(f.exists(f.repo), "the main checkout stays");
  assert.match(result.out, /Removed 1, kept 0/);
});

test("--yes keeps a worktree with an uncommitted tracked change", (t) => {
  const f = fixture(t);
  const path = commitOn(t, f, "wt-dirty", "feat/dirty");
  f.merged("feat/dirty");
  f.write(path, "dirty.txt", "edited\n");
  f.git(path, "add", "dirty.txt");
  f.write(path, "dirty.txt", "edited again\n");

  const result = f.run(f.repo, "--yes");

  assert.equal(result.status, 0, result.out);
  assert.ok(f.exists(path), "a dirty worktree is never removed");
  assert.ok(f.branches().includes("feat/dirty"));
  assert.match(result.out, /uncommitted tracked changes/);
});

test("--yes keeps a worktree whose branch has an open PR", (t) => {
  const f = fixture(t);
  const path = commitOn(t, f, "wt-open", "feat/open");
  f.merged("feat/open");
  f.setPr("feat/open", "12 OPEN\n");

  const result = f.run(f.repo, "--yes");

  assert.equal(result.status, 0, result.out);
  assert.ok(f.exists(path));
  assert.match(result.out, /open PR #12/);
});

test("--yes keeps a worktree whose PR closed without a merge", (t) => {
  const f = fixture(t);
  const path = commitOn(t, f, "wt-closed", "feat/closed");
  f.merged("feat/closed");
  f.setPr("feat/closed", "9 CLOSED\n");

  const result = f.run(f.repo, "--yes");

  assert.equal(result.status, 0, result.out);
  assert.ok(f.exists(path));
  assert.match(result.out, /closed unmerged PR #9/);
});

test("--yes removes a squash-merged worktree whose branch is not an ancestor", (t) => {
  const f = fixture(t);
  const path = commitOn(t, f, "wt-squash", "feat/squash", "squashed change\n");
  f.git(f.repo, "merge", "-q", "--squash", "feat/squash");
  f.git(f.repo, "commit", "-q", "-m", "squash feat/squash");
  f.git(f.repo, "update-ref", "refs/remotes/origin/main", "main");
  assert.throws(() => f.git(f.repo, "merge-base", "--is-ancestor", "feat/squash", "main"));

  const result = f.run(f.repo, "--yes");

  assert.equal(result.status, 0, result.out);
  assert.ok(!f.exists(path), result.out);
  assert.match(result.out, /content/);
});

test("--yes keeps a branch that is not merged and has no PR", (t) => {
  const f = fixture(t);
  const path = commitOn(t, f, "wt-unmerged", "feat/unmerged");

  const result = f.run(f.repo, "--yes");

  assert.equal(result.status, 0, result.out);
  assert.ok(f.exists(path));
  assert.ok(f.branches().includes("feat/unmerged"));
  assert.match(result.out, /not merged/);
});

test("--yes keeps any worktree when gh cannot report the PR state", (t) => {
  const f = fixture(t);
  const path = commitOn(t, f, "wt-unknown", "feat/unknown");
  f.merged("feat/unknown");
  writeFileSync(join(f.base, "prs", "fail"), "");

  const result = f.run(f.repo, "--yes");

  assert.equal(result.status, 0, result.out);
  assert.ok(f.exists(path));
  assert.match(result.out, /PR state unknown/);
});

test("the main checkout is never listed as removable", (t) => {
  const f = fixture(t);

  const result = f.run(f.repo, "--yes");

  assert.equal(result.status, 0, result.out);
  assert.doesNotMatch(result.out, new RegExp(`${f.repo}.*would remove`));
  assert.ok(f.exists(f.repo));
  assert.match(result.out, /Removed 0, kept 0/);
});

test("the worktree that runs the script is kept", (t) => {
  const f = fixture(t);
  const path = commitOn(t, f, "wt-current", "feat/current");
  f.merged("feat/current");

  const result = f.run(path, "--yes");

  assert.equal(result.status, 0, result.out);
  assert.ok(f.exists(path));
  assert.match(result.out, /current worktree/);
});
