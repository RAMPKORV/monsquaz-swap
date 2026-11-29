// Release gate: a tag can publish only when the full CI workflow (ci.yml)
// succeeded on the exact tagged commit (MSW-191).
//
// The decision is a pure function of the tag's commit SHA and the ci.yml runs
// on GitHub. The workflow calls this script; scripts/tests/release-gate.test.mjs
// covers the decision without the network.
import { execFileSync } from "node:child_process";
import { pathToFileURL } from "node:url";

const WORKFLOW = "ci.yml";

/**
 * Decide whether ci.yml passed on `sha`.
 *
 * @param {Array<{id?: number, head_sha?: string, status?: string, conclusion?: string|null}>} runs
 * @param {string} sha
 * @returns {{ok: boolean, reason: string}}
 */
export function decideCiGate(runs, sha) {
  if (!sha) {
    return { ok: false, reason: "the tag does not resolve to a commit" };
  }
  const matching = (runs || [])
    .filter((run) => run.head_sha === sha)
    .sort((a, b) => Number(a.id ?? 0) - Number(b.id ?? 0));
  if (matching.length === 0) {
    return { ok: false, reason: `${WORKFLOW} has not run on ${sha}` };
  }
  // The newest run decides. An older success cannot cover a newer failure or
  // a re-run that is still in progress.
  const latest = matching[matching.length - 1];
  if (latest.status !== "completed") {
    return { ok: false, reason: `${WORKFLOW} is ${latest.status} on ${sha}, not finished` };
  }
  if (latest.conclusion !== "success") {
    return {
      ok: false,
      reason: `${WORKFLOW} on ${sha} concluded '${latest.conclusion}', not success`,
    };
  }
  const id = latest.id === undefined ? "" : ` (run ${latest.id})`;
  return { ok: true, reason: `${WORKFLOW} succeeded on ${sha}${id}` };
}

function gh(args) {
  return execFileSync("gh", args, { encoding: "utf8" });
}

/** Read one page of the ci.yml runs for a commit. */
export function fetchCiRuns(repo, sha) {
  const body = gh([
    "api",
    `repos/${repo}/actions/workflows/${WORKFLOW}/runs?head_sha=${sha}&per_page=100`,
  ]);
  return JSON.parse(body).workflow_runs || [];
}

/** Resolve a tag to the commit SHA through the API, so no git checkout is needed. */
export function resolveTagSha(repo, tag) {
  return gh(["api", `repos/${repo}/commits/${encodeURIComponent(tag)}`, "--jq", ".sha"]).trim();
}

function parseArgs(argv) {
  const out = { tag: "", explain: false };
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === "--tag") out.tag = argv[++i] || "";
    else if (argv[i] === "--explain") out.explain = true;
  }
  return out;
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  const repo = process.env.GITHUB_REPOSITORY || "";
  if (!repo) {
    console.error("release-gate: GITHUB_REPOSITORY is not set");
    process.exit(2);
  }
  if (!args.tag) {
    console.error("release-gate: --tag is required");
    process.exit(2);
  }
  let sha;
  try {
    sha = resolveTagSha(repo, args.tag);
  } catch (error) {
    console.error(`release-gate: REFUSE: cannot resolve tag ${args.tag} in ${repo}`);
    console.error(`release-gate: ${String(error.stderr || error.message).trim()}`);
    process.exit(1);
  }
  let runs;
  try {
    runs = fetchCiRuns(repo, sha);
  } catch (error) {
    console.error(`release-gate: REFUSE: cannot read the ci.yml runs for ${sha}`);
    console.error(`release-gate: ${String(error.stderr || error.message).trim()}`);
    process.exit(1);
  }
  const decision = decideCiGate(runs, sha);
  if (args.explain) {
    console.log(`release-gate: tag=${args.tag}`);
    console.log(`release-gate: repository=${repo}`);
    console.log(`release-gate: commit=${sha}`);
    console.log(`release-gate: ci.yml runs=${runs.length}`);
    for (const run of runs) {
      console.log(
        `release-gate:   run ${run.id} status=${run.status} conclusion=${run.conclusion} sha=${run.head_sha}`,
      );
    }
  }
  console.log(`release-gate: ${decision.ok ? "ALLOW" : "REFUSE"}: ${decision.reason}`);
  process.exit(decision.ok ? 0 : 1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main();
}
