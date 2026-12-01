# Linting

This document owns the lint tools, their scope, their blocking status, and the
suppression process. It encodes D-083 and the tooling parts of D-082. The
tool configs, the `scripts/lint.sh` entry point, the CI job, and the staged
hook land in MSW-146. The Rust gate lands in MSW-145, with `scripts/lint.sh
--check` covering fmt, Clippy, and the UI lint. The Stylelint gate lands
in MSW-144.

The rules are normative now. A new finding is a review finding even before the
tool blocks CI.

## One entry point

`scripts/lint.sh` is the only local and CI entry point.

| Mode | Behaviour |
|---|---|
| `--check` | run every blocking tool for the local full gate; exit 1 on a finding |
| `--check --ci` | run the CI lint subset; exclude tools owned by the Rust, UI, and design jobs |
| `--fix` | apply the safe fixers for the selected scope, then run the matching check |
| `--json` | write `target/lint/report.json` and print the summary |
| `--staged` | run the fast tools on staged files only |

Rules:

- `--check` runs all tools, not the first failure. It writes one log per tool
  under `target/lint/`.
- `--check --ci` is the only mode that the `lint` CI job runs. It owns Prettier,
  ESLint, Ruff, ShellCheck, actionlint, zizmor, gitleaks, lychee, markdownlint,
  Stylelint, knip, typos, `pnpm audit`, and the mypy advisory. It excludes
  `tsc` and the UI build/test (`ui` job), `cargo fmt`, Clippy, rustdoc,
  `cargo deny`, and the workspace test (`rust` job), and the design gate
  (`design` job). The excluded gates still block. They do not run twice.
- `--fix` runs Prettier, ESLint `--fix`, Ruff `--fix`, Stylelint `--fix`, and
  `cargo fmt` for the selected scope. It does not hide a finding. It reruns the
  matching check and exits non-zero when a finding remains.
- `--json` emits one object with `ok`, `durationMs`, and a `tools` array. Each
  tool entry has `name`, `status`, `findings`, and `log`. The JSON is for CI and
  dashboards. The text summary is for humans.
- `--staged` is for the hook. It runs only the fast tools, only on staged files.
- Exit code 0 means clean. Exit code 1 means a finding. Exit code 2 means a tool
  is missing or its config is invalid. A missing tool is not a pass.
- Do not add a second wrapper script. A new tool joins this entry point.

## Tool matrix

"Runtime" is the environment that runs the tool. "Owner" is the config owner.

| Tool | What it checks | Runtime | Pull request | Nightly | Owner |
|---|---|---|---|---|---|
| Prettier | format for TS, CSS, SCSS, JSON, YAML, Markdown | Node 26 | blocking | - | MSW-146 |
| ESLint | TypeScript and JavaScript correctness, React hooks, imports, JSX accessibility | Node 26 | blocking | - | MSW-146 |
| `tsc` | TypeScript types, including `noUncheckedIndexedAccess` | Node 26 | blocking | - | MSW-146 |
| Ruff | Python lint and format | Python 3.12 | blocking | - | MSW-146 |
| ShellCheck | shell scripts under `scripts/` and `bin/` | OS | blocking | - | MSW-146 |
| actionlint | workflow syntax and shell steps | binary | blocking | - | MSW-146 |
| zizmor | workflow security: pins, permissions, injection | binary | blocking for high severity | advisory for low and medium | MSW-146 |
| gitleaks | secrets in the diff | binary | blocking | blocking full history | MSW-146 |
| cargo-deny | Rust advisories, bans, licenses, sources | Rust | blocking | - | MSW-145 |
| lychee | links | binary | blocking for local links, offline | external links advisory | MSW-146 |
| markdownlint | Markdown structure and style | Node 26 | blocking | - | MSW-146 |
| Stylelint | SCSS structure and token usage | Node 26 | blocking | - | MSW-144 |
| knip | unused TS files, exports, and dependencies | Node 26 | blocking | - | MSW-146 |
| mypy | Python types | Python 3.12 | advisory until typed | - | MSW-146 |
| CodeQL | JS/TS, Python, and Actions security queries | GitHub | - | blocking for high and critical | MSW-146 |
| typos | spelling in source, docs, and identifiers | binary | blocking | - | MSW-145 |
| Rust gate | fmt, Clippy pedantic, rustdoc warnings | Rust | blocking | - | MSW-145 |

Job ownership:

- `lint` (`--check --ci`): Prettier, ESLint, Ruff, ShellCheck, actionlint,
  zizmor, gitleaks, lychee, markdownlint, Stylelint, knip, typos,
  `pnpm audit`, and the mypy advisory.
- `rust`: `cargo fmt`, Clippy pedantic, rustdoc, `cargo deny`, and the
  workspace test.
- `ui`: `tsc`, the UI tests, and the UI build.
- `design`: `scripts/design-check.sh`.

No blocking tool runs in two jobs.

Rules:

- A blocking finding fails the pull request.
- An advisory finding prints and is tracked. It does not fail the pull request.
- A high or critical security finding is blocking, even when the tool is
  otherwise advisory.
- The lint job does not run tests, builds, installers, or the design gate. They
  have their own jobs.
- A new tool needs a decision, an owner, a scope, and a reason. Do not add a
  tool that duplicates an existing rule with another threshold.

## Blocking policy

- Fix all current findings before a tool becomes blocking. D-083 sets this rule.
- Do not add a long-lived baseline. A baseline hides new findings in old noise.
- A temporary advisory phase is allowed when the fix is large and has an issue.
  The phase ends at a named milestone. It is not a baseline.

The first landing has one counted exception. The tree already contains the
findings, and the change must not reformat or rework it (MSW-146). Each tool
records its current findings, with a count, in a baseline file:

| Tool | Baseline | Findings at adoption |
|---|---|---|
| ESLint | `ui/.eslint-baseline.json` | 41 |
| Prettier | `ui/prettier-baseline.json` | 82 files |
| Ruff | `ruff-baseline.json` | 17 |
| ShellCheck and actionlint | `shell-baseline.json` | 10 |

A finding that the baseline does not cover fails the gate. A fixed finding
shows as stale. Remove the entries as the findings are fixed, then delete the
baseline file. Removing all four baselines is the remaining MSW-146 work.
- Do not lower a threshold, disable a rule, or exclude a directory to pass.
- When a formatter and a linter disagree on layout, the formatter owns the
  layout. Disable the linter rule with a reason. Do not fight the formatter.
- A generated file can be excluded when the generator owns it. Record the
  generator and the issue.
- A vendored or third-party file can be excluded. Record the source and the
  license.
- A suppression is per finding. It is not a per-file or per-directory mute.
- The first pass is about 80 findings plus the action pinning. Fix them; do not
  classify them as debt.

Advisory scopes:

| Scope | Kind | Issue | End |
|---|---|---|---|
| mypy on `tools/project` | phase | MSW-146 | the tracker is typed and `mypy` passes; review by 2027-06-30 |
| zizmor low and medium | permanent severity split | MSW-146 | not a phase |
| lychee external links | permanent offline limitation | MSW-146 | not a phase |

An advisory phase has an issue, an end condition, and a review date. A severity
split or an offline limitation is permanent and says so.

## CI job and pre-commit

CI:

- One `lint` job in `.github/workflows/ci.yml`. It runs in parallel with the
  existing jobs and holds the `--ci` subset. The subset owns the tools in "Job
  ownership" and no others.
- Clippy, rustdoc, `cargo deny`, and the workspace test stay in the existing
  `rust` job. `src-tauri` embeds `ui/dist` and links WebKitGTK. The `tsc` check
  stays in the existing `ui` job. The design gate stays in the `design` job.
  The 90-second job does not duplicate them.
- Target: 90 seconds on a 4-core runner. `timeout-minutes: 5`.
- `scripts/lint.sh --check --ci --json` is the only command. The job stores
  `target/lint/` as an artifact on failure.
- Install the pinned binaries with a checksum. Cache them with a key that
  includes the version.
- Add `lint` to the `needs` list of `ci-gate`. A failed lint job fails the gate.
- The job uses Node 26 and Python 3.12. It must not install the Tauri system
  libraries.
- Tool-level parallelism belongs inside `scripts/lint.sh`. Do not create one CI
  job per tool.
- If the blocking set grows past 90 seconds, move an advisory tool to nightly.
  Do not remove a correctness or security tool from the gate.

Pre-commit:

- Use a small `.githooks/pre-commit` hook that calls
  `scripts/lint.sh --staged`. Do not add the Python `pre-commit` framework.
- Install it once with `git config core.hooksPath .githooks`.
- The hook runs Prettier, ESLint, Ruff, ShellCheck, actionlint, and gitleaks on
  the staged files. Stylelint, markdownlint, and typos join when they land.
- The hook does not run Clippy, cargo-deny, knip, mypy, CodeQL, or the test
  suite. They are too slow or project-wide.
- The hook checks by default. `scripts/lint.sh --fix --staged` is an explicit
  opt-in.
- A bypass with `--no-verify` needs a reason in the pull request. CI still runs
  the full gate.
- CI is the authority. The hook is a convenience for the common mistake.

## Suppression and the exceptions register

A suppression needs three things:

1. The narrowest tool syntax for one line or one item.
2. A reason.
3. An issue key.

Examples:

```ts
// eslint-disable-next-line no-console -- MSW-###: the CLI must print the report
```

```rust
#[expect(clippy::too_many_arguments, reason = "MSW-###: FFI signature is fixed")]
```

```sh
# shellcheck disable=SC2086 # MSW-###: the word split is the tested behaviour
```

Rules:

- No blanket disable: no file-level `eslint-disable`, no `# noqa` at the top of
  a file, no `stylelint-disable` without a description, no crate-level
  `#![allow]`.
- A suppression without an issue fails review. The tool cannot check the issue,
  so the reviewer must.
- Enable the unused-suppression checks: ESLint
  `reportUnusedDisableDirectives`, Stylelint `reportNeedlessDisables`, Ruff
  `RUF100`, and Rust `#[expect]`.
- Remove a suppression when the finding is fixed.
- Do not add a baseline file. Use the register for an accepted finding.

Register format:

| Tool | Rule | Path | Reason | Issue | Expiry |
|---|---|---|---|---|---|
| example only | rule id | file | why the finding is accepted | MSW-### | date |

Current entries: none. Add a row only when a finding is accepted. Keep the
register short; a long register is a design problem.

## Security and supply chain

| Control | Tool | Cadence | Blocking |
|---|---|---|---|
| Rust advisories, bans, licenses, sources | cargo-deny | every pull request | yes |
| JavaScript dependency advisories | `pnpm audit --prod --audit-level high` | every pull request | yes for high and critical |
| Dependency updates | Dependabot | weekly | no; the pull request runs the gate |
| Workflow security | zizmor | every pull request | yes for high severity |
| Secret scan of the diff | gitleaks | every pull request | yes |
| Secret scan of full history | gitleaks | nightly | yes for the nightly job |
| Static security queries | CodeQL | nightly | yes for high and critical |
| Action pinning | zizmor and review | every pull request | yes |

Rules:

- Pin every `uses:` to a full 40-character commit SHA. Put the version in a
  comment:
  ```yaml
  - uses: actions/checkout@<40-char-sha> # v7.0.0
  ```
- Dependabot updates the SHA. Enable the `github-actions` ecosystem.
- Add the `pip` ecosystem to `.github/dependabot.yml` for
  `/specs/requirements`, which has a `requirements.txt`. The tracker uses only
  the standard library today. Add `/tools/project` when it gains a manifest.
- Keep the existing cargo and npm groups. A grouped update is one pull request
  and one CI run.
- `cargo-deny` runs on the committed `Cargo.lock`. Put the issue in `reason`
  and the review date in `expiry`:
  ```toml
  [advisories]
  ignore = [
    { id = "RUSTSEC-0000-0000", reason = "MSW-###: not reachable", expiry = "2027-06-30" },
  ]
  ```
- Run `pnpm audit` with the frozen lockfile. Do not run an unfrozen install in
  CI.
- Rotate a leaked secret. Do not only delete the commit.
- A gitleaks allowlist entry needs a reason. Do not allowlist a token pattern.
- CodeQL covers `javascript-typescript`, `python`, and `actions`. Rust is
  covered by Clippy, cargo-deny, and the formal gates. Add Rust to CodeQL only
  with a decision and a measured run.
- A nightly security failure opens an issue and blocks the next release. It does
  not block an unrelated pull request.
- Do not commit a token, a key, a `.env` file, or a local database.

## Why this matters

The curated ESLint run found real defects before the rules existed. These are
the reason the gate is blocking, not a style preference.

| Finding | Lint rule | Where |
|---|---|---|
| The demo rendered `[object Object]` | `@typescript-eslint/no-base-to-string` and `restrict-template-expressions` | demo data in the UI |
| An async `notify` was used as a click handler | `@typescript-eslint/no-misused-promises` | `ui/src/App.tsx` |
| A ref was written during render | `react-hooks/refs` | `ui/src/components.tsx` |
| An effect missed a dependency | `react-hooks/exhaustive-deps` | `ui/src/App.tsx` |
| A guild refresh read `nextGuilds[0]` before the empty-list guard existed | `noUncheckedIndexedAccess` and TypeScript strictness | `ui/src/views/BotSetup.tsx` |

The first is a visible data bug. The second is an unhandled rejection. The
third is a concurrent-render hazard. The fourth is a stale closure. The fifth
was a crash after a guild is removed; the current code guards the empty list.
Each one is cheaper to catch in lint than in a release.

## Intentionally not enforced

| Not used | Reason | Revisit when |
|---|---|---|
| jscpd | duplication thresholds are noisy and the shortcut-debt scan covers real duplication | a duplicated rule causes a defect |
| yamllint | actionlint covers the workflows and Prettier formats YAML | a YAML file outside the workflows appears |
| taplo | the workspace has few manifests and formatting them adds churn | TOML becomes a product input |
| Vale | `scripts/ste-lint.mjs` is the project-specific prose gate; a second style package would conflict with the glossary | the STE linter cannot express a needed rule |
| sqlfluff | SQL lives in Rust strings and migrations; sqlfluff cannot parse the embedded strings | SQL moves to standalone files |
| full pre-commit on the whole repo | slow and duplicates CI; the staged hook covers the fast mistakes | a class of defect reaches CI twice |
| cargo-audit | cargo-deny covers advisories | cargo-deny drops the advisory check |
| cspell | typos covers code and docs | typos misses a project term |
| Clippy nursery | unstable and noisy (D-082) | a nursery lint becomes stable |
| ESLint on Rust | the Rust gate owns Rust | never |

Do not add a tool from this table without a decision. Do not keep a disabled
tool in the config "for later".

## Rollout

| Issue | Scope |
|---|---|
| MSW-144 | SCSS split, Stylelint, the compiled design gate, spacing batches |
| MSW-145 | Rust workspace lints, Clippy pedantic cleanup, cargo-deny, rustdoc, typos, `scripts/lint.sh --check` |
| MSW-146 | ESLint, Prettier, Ruff, ShellCheck, actionlint, zizmor, gitleaks, lychee, markdownlint, knip, mypy, CodeQL, `scripts/lint.sh`, CI job, hook, Dependabot pip |

Order:

1. Add the tool and its config.
2. Run it on the whole repo.
3. Fix every finding or add a narrow suppression with an issue.
4. Make it blocking.
5. Seed one failure and prove that the gate catches it.
6. Run the staged hook on a staged file and prove that it catches it.
7. Record the evidence in the issue.

A tool that is added but not blocking is not done. A tool that blocks but has a
baseline is not done.

## Commands

```bash
scripts/lint.sh --check
scripts/lint.sh --check --ci
scripts/lint.sh --staged
scripts/lint.sh --update
```

MSW-146 lands in batches. This batch supports `--check`, `--ci`, `--staged`,
and `--update`. `--fix` and `--json` follow. Until then, fix by hand and read
the text summary.

Until MSW-146 lands, use the individual commands from `docs/RUST_STANDARD.md`
and the design gate from `ai-rules/DESIGN.md`. This document is the contract for
the entry point that MSW-146 adds.

## Review checklist

- [ ] The finding is fixed, not baselined.
- [ ] A suppression has a reason and an issue.
- [ ] The suppression is one line or one item.
- [ ] The tool is in the matrix with an owner.
- [ ] A blocking tool fails the pull request.
- [ ] The lint job runs `--check --ci` and stays under 90 seconds.
- [ ] The lint job does not duplicate the Rust, UI, or design jobs.
- [ ] An advisory phase has an issue, an end condition, and a review date.
- [ ] The hook runs only the fast tools on staged files.
- [ ] An action is pinned to a full SHA.
- [ ] A dependency advisory has an owner and a date.
- [ ] The tool does not duplicate an existing rule with another threshold.
