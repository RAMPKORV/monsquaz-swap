---
name: simplicity
description: Apply the Monsquaz Swap simplicity rules, review a change by reading the touched code and its callers, and audit a change or the repository for the highest-impact fix. Use on any coding task, and when asked to review, audit, simplify, find dead code, validate a shortcut, or check for over-engineering.
---

# Simplicity

`ai-rules/SIMPLICITY.md` owns the rules, the finding format, and the
`shortcut:` convention. Read it. `ai-rules/WORKFLOW.md` owns the ceremony
tiers and the review loops. `ai-rules/SIMPLICITY.md` is the project form of
the always-on lean-ctx ladder.

## Always on

Before you write: scope first. List callers, tests, fixtures, config, exports,
and data risk. Then take the first rung of the ladder that fully works:
skip, reuse, standard library or platform, installed dependency, one line,
minimum. Do not cut validation, data-loss handling, security, anonymity,
accessibility, a `must` requirement, or requested behaviour. End the task with
`skipped / not checked / risk: ...`.

## Review

Target: the current diff and every file that the diff touches. Read the touched
code and its callers, not only the diff.

Check bugs, security, real load, risky code without a test, slow paths, and
what to cut. Use the project evidence that applies: the invariants in
`AGENTS.md`, `ai-rules/DOMAIN.md`, `scripts/formal/check.sh`,
`scripts/requirements-check.sh`, and `docs/UI_REVIEW.md` for UI work.

Report each finding in the `ai-rules/SIMPLICITY.md` format:
`severity | file:line | what | why | fix | consequence`.
Rank `must-fix`, `should-fix`, and `nit`. End with `ship`, `fix first`, or
`do not ship`. Do not give the implementer your conclusions before the review.

## Audit

Target: the changed area after the correctness review, or the whole repository
before a release. `ai-rules/WORKFLOW.md` owns the tier rule for this loop. Map
the entry points and the data flow first. The audit uses the project standards,
not personal taste: `ai-rules/SIMPLICITY.md`, D-077, D-079, D-080, the Rust,
CSS, and lint standards (D-081 to D-083) when they land, the shortcut debt
report, the UI, formal, requirement, and design gates, and the test suite.
State the source of each finding. Do not report a style preference as a
`must-fix`.

Report the same finding format, ranked "fix this first". Fix every `must-fix`
and blocking violation. Fix a `should-fix` or record the reason. For `standard`
and `full`, re-run all gates and start a fresh reviewer until two consecutive
rounds find no `must-fix` and no standards violation. For `light`, run one pass
under the always-on rules. A repeated finding is a process failure. Add no
feature. Do not cut any never-cut item in `ai-rules/SIMPLICITY.md`. Delete a
proof only under D-075. Delete any other rule or artifact only with a recorded
reason and a linked issue. Record each round and its evidence in the tracker.

## Shortcut debt

Run `node scripts/shortcut-debt.mjs` and read
`docs/generated/SHORTCUT_DEBT.md`. A shortcut without an upgrade trigger is a
`must-fix`. A shortcut that guards a never-cut item is a `must-fix`.
