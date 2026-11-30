// MSW-191 and MSW-194: the release gate and the action pinning policy.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const workflows = join(root, ".github", "workflows");
const release = readFileSync(join(workflows, "release.yml"), "utf8");

test("release publish needs the CI gate and the gate needs nothing but CI", () => {
  assert.match(release, /^  ci-gate:$/m);
  assert.match(release, /node scripts\/release-gate\.mjs --tag "\$TAG"/);
  assert.match(release, /^  prepare:\n(?:.*\n)*?    needs: \[ci-gate\]$/m);
  assert.match(release, /^  publish:\n(?:.*\n)*?    needs: \[ci-gate, prepare, finalize\]$/m);
});

test("release has a dry run that cannot publish", () => {
  assert.match(release, /^      dry_run:$/m);
  assert.match(release, /^  dry-run:$/m);
  assert.match(release, /if: \$\{\{ github\.event_name == 'workflow_dispatch' && inputs\.dry_run \}\}/);
  // The real jobs are skipped on a dry run, so no draft is created.
  assert.match(
    release,
    /if: \$\{\{ github\.event_name != 'workflow_dispatch' \|\| inputs\.dry_run != true \}\}/,
  );
  assert.doesNotMatch(release, /^  dry-run:\n(?:.*\n)*?tauri-action/m);
});

test("the publish verification names the repository", () => {
  assert.match(
    release,
    /gh release view "\$TAG" -R "\$GITHUB_REPOSITORY" --json tagName,isDraft,isPrerelease,assets/,
  );
  const unqualified = release
    .split("\n")
    .filter((line) => /gh release (view|create|download|upload)/.test(line))
    .filter((line) => !line.includes("-R "));
  assert.deepEqual(unqualified, []);
});

test("every external action is pinned to a commit SHA with its version", () => {
  for (const name of readdirSync(workflows).filter((file) => file.endsWith(".yml"))) {
    const text = readFileSync(join(workflows, name), "utf8");
    for (const line of text.split("\n")) {
      const match = line.match(/^\s*(?:- )?uses: ([^ ]+)$/);
      if (!match || match[1].startsWith("./")) continue;
      assert.match(
        match[1],
        /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+@[0-9a-f]{40}$/,
        `${name}: not SHA-pinned: ${match[1]}`,
      );
      assert.match(line, / # v?[0-9]/, `${name}: missing version comment: ${line.trim()}`);
    }
  }
});
