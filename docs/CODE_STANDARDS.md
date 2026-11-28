# Code standards

This page is the index for the code standards. It states the precedence and the
owner of each rule. The standards are normative for code in this repository.
`AGENTS.md` and `ai-rules/WORKFLOW.md` own the working process.

## Precedence

A conflict resolves in this order:

1. The non-negotiable invariants in `AGENTS.md`.
2. An accepted project decision in `ai-rules/DECISIONS.md` or the tracker
   (D-029 and later).
3. The standards in this set.
4. A tool default, a third-party style guide, or a framework convention.

A decision cannot override an invariant. A decision can explain or narrow an
invariant, but the invariant wins. A decision that conflicts with an invariant
is a defect in the decision.

Do not change a standard to match a tool default. Change the tool config.

A rule that changes a locked contract needs a tracker decision or an ADR. A
rule that explains or narrows an existing decision can land in a docs pull
request. A rule without an owner and a check is advice, not a standard.

## Documents

| Document | Scope | Enforced by | Issue |
|---|---|---|---|
| [`RUST_STANDARD.md`](RUST_STANDARD.md) | module boundaries, errors, panics, time, DB, naming, function shape, tests, unsafe, docs, allows | Clippy pedantic, rustdoc, cargo-deny, typos | MSW-145 |
| [`CSS_STANDARD.md`](CSS_STANDARD.md) | SCSS layout, tokens, mixins, BEM, specificity, breakpoints, themes, gate split | Stylelint and `scripts/design-check.sh` | MSW-144 |
| [`LINTING.md`](LINTING.md) | tool matrix, blocking policy, CI job, hook, security, suppressions | `scripts/lint.sh` and the `lint` CI job | MSW-146 |
| [`UI_REVIEW.md`](UI_REVIEW.md) | screenshot matrix, review waves, UX contract checks, stop condition | design gate and fresh review waves | ongoing |
| [`FORMAL_METHODS.md`](FORMAL_METHODS.md) | TLA+, Verus, Z3, models, gates, trusted gap | `scripts/formal/check.sh` and `scripts/requirements-check.sh` | D-037, D-076 |
| [`../ai-rules/STE.md`](../ai-rules/STE.md) | ASD-STE100. The linter gates `specs/features/**` and `docs/EVENT_SETTINGS.md`; `docs/PRD.md`, `docs/RUNBOOK.md`, and `ai-rules/**` are advisory | `node scripts/ste-lint.mjs` | D-038 |
| [`../ai-rules/DESIGN.md`](../ai-rules/DESIGN.md) | design policy, Refract gate, baseline, locked rules | `scripts/design-check.sh` | D-029, D-046, D-047, D-048 |
| [`../ai-rules/TESTING.md`](../ai-rules/TESTING.md) | test layers, fixtures, properties, mutation, flake policy | CI, `scripts/check.sh`, and `scripts/mutants.sh` | MSW-097 |
| [`../ai-rules/DECISIONS.md`](../ai-rules/DECISIONS.md) | the decision log | review | - |
| [`../ai-rules/SIMPLICITY.md`](../ai-rules/SIMPLICITY.md) | code simplicity and shortcut debt | review and `scripts/shortcut-debt.mjs` | MSW-143 |

`ai-rules/SIMPLICITY.md` is the code-simplicity owner. Do not copy its rules
here. The code standards docs are outside the linter file set. Review them
against STE by hand.

## Decisions encoded

| Decision | Subject | Standard |
|---|---|---|
| D-081 | SCSS with sass-embedded; tokens stay CSS custom properties; compiled gate | `CSS_STANDARD.md` |
| D-082 | full Clippy pedantic, nursery off, moving stable, cargo-deny, rustdoc, typos | `RUST_STANDARD.md` |
| D-083 | broad lint set, one entry point, parallel job under 90 seconds, staged hook | `LINTING.md` |
| D-084 | Rust safety and integrity before the release | `RUST_STANDARD.md`, MSW-147 |
| D-077, D-078 | no re-entry of known values; simplification is a gate | `UI_REVIEW.md`, `ai-rules/WORKFLOW.md` |
| D-079 | field provenance, typed targets, action registry, copy catalog, step bounds | `UI_REVIEW.md` |
| D-080 | two consecutive clean UX rounds | `UI_REVIEW.md` |
| D-029, D-046, D-047, D-048 | design scales, brand, gate rules | `CSS_STANDARD.md`, `ai-rules/DESIGN.md` |
| D-037, D-071, D-076 | formal program, Rust-first proofs, requirement consistency | `FORMAL_METHODS.md` |
| D-038 | STE lint and Gherkin traceability | `ai-rules/STE.md` |

D-077 and later are tracker decisions. Read them with
`./bin/project decision show D-081`. The hand-written log in
`ai-rules/DECISIONS.md` covers D-001 to D-076.
`project/ledger/current.jsonl` is the committed export. After a tracker write,
run `./bin/project export` before the merge.

D-084 names MSW-140 for the structural refactors. The tracker issue MSW-140 is
the dead-code cleanup, not the split. `RUST_STANDARD.md` records the mismatch.

## Enforcement

The docs are not the gate. The gate is a command.

| Area | Command | Current state |
|---|---|---|
| Rust format | `cargo fmt --all -- --check` | runs in CI |
| Rust lints | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | pedantic config lands in MSW-145 |
| Rust docs | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features` | lands in MSW-145 |
| Rust supply chain | `cargo deny check` | lands in MSW-145 |
| Spelling | `typos` | lands in MSW-145 |
| UI types and tests | `pnpm --dir ui typecheck`, `pnpm --dir ui test` | runs in CI |
| Design and CSS render | `scripts/design-check.sh` | runs in CI; SCSS compile lands in MSW-144 |
| SCSS source | `pnpm --dir ui exec stylelint "src/**/*.scss"` | lands in MSW-144 |
| All-language lint | `scripts/lint.sh --check` locally; `scripts/lint.sh --check --ci` in CI | lands in MSW-146 |
| Spec language | `node scripts/ste-lint.mjs` | runs in CI |
| Scenario trace | `node scripts/trace-scenarios.mjs --check` | runs in CI |
| Requirements | `scripts/requirements-check.sh --check` | runs in CI |
| Formal models | `scripts/formal/check.sh` | runs in CI for a mapped change |
| Full local check | `scripts/check.sh` | runs the current gates; the new gates join after the enforcement issues land |

A change is not done when a gate is skipped. If a tool is not installed, the
check fails. A skip recorded in the pull request does not make the gate pass.

## Changing a standard

1. Name the defect or the risk that the rule prevents.
2. Check the decision log. A locked contract needs a decision first.
3. Write the rule, its owner, and its check in the same pull request.
4. Add the check in the enforcement issue, or link the issue that will add it.
5. Review the rule against a real file in this repository. A rule with no
   example in this repo is too generic.
6. Do not add a rule that duplicates an existing owner with another threshold.
7. Do not add a rule that a tool cannot check without a manual process.

The standards use ASD-STE100. Run `node scripts/ste-lint.mjs` after a change.

## Related process

- Work loop, batching, worktrees, review: `ai-rules/WORKFLOW.md`.
- Product contract: `docs/PRD.md`.
- Event settings: `docs/EVENT_SETTINGS.md`.
- Architecture: `docs/ARCHITECTURE.md` and `ai-rules/ARCHITECTURE.md`.
- Test strategy: `ai-rules/TESTING.md` and `docs/TEST_PLAN.md`.
- Release process: `ai-rules/RELEASES.md`.
