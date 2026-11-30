# Workflow

Lean, research-first TDD with one batch or issue per worktree. The tracker is
the durable memory; chat is not. We keep the scaffold's issue tree, decisions,
evidence, and append-only ledger, but **not** its PRD/sign-off gates. The
product contract is hand-written in `docs/`.

## The loop

1. **Orient.** `./bin/project status`, `./bin/project next`, then read
   `docs/PRD.md`, `docs/EVENT_SETTINGS.md`, and the issue. If the issue touches
   a requirement, setting, decision, or scenario, read
   `specs/requirements/README.md`.
2. **Claim.** `./bin/project issue claim MSW-### --as-agent <name>`.
   Respect the batch WIP limit (6). Claim every issue in the batch.
3. **Worktree.** `./bin/project worktree new MSW-### --as-agent <name>` for
   the first issue. See "PRD gate and `--force`" below. Work the other batch issues in that worktree; do not make a
   second worktree. Worktrees live in `../MonsquazSwap-worktrees/`, outside the
   repo. Never share a mutable SQLite DB across worktrees.
4. **Research.** Codebase first, then official docs/web. Record sources and
   findings in the tracker (`source add`, `finding add`, `issue note add`).
   A factual unknown that can change the plan becomes a timeboxed spike.
5. **Scope.** List every place that the change must reach: callers, tests,
   fixtures, config, exports, migrations, and generated files. List the user
   data that the change can destroy, expose, or leave inconsistent. List the
   participant-visible surface that it can alter before the reveal. A feature
   that nobody requested is not scope. Do not specify before this list exists.
   `ai-rules/SIMPLICITY.md` owns the rule.
6. **Specify.** Write or update a scenario in `specs/features/`. State the
   observable behaviour, the error path, and the verification command. Write
   the spec in ASD-STE100 Simplified Technical English (`ai-rules/STE.md`).
   Tag a scenario `@pending` until a test proves it (`ai-rules/GHERKIN.md`).
   Update the requirement model in `specs/requirements/` for a requirement,
   setting, decision, or scenario change. Run
   `scripts/requirements-check.sh`.
7. **Red.** Add the smallest failing test. For Rust domain behaviour, a unit
   test or `proptest` property. For a user journey, a cucumber-rs scenario.
8. **Green.** Implement the minimum with the ladder in
   `ai-rules/SIMPLICITY.md`. Do not add an abstraction, wrapper, config, or
   dependency that the task does not need.
9. **Refactor.** Remove duplication, keep the domain pure, rerun tests.
10. **Simplify.** Apply D-077 to every user-facing flow that you add or change.
   Classify each field, step, dialog, command, and confirmation as `REMOVE`,
   `DERIVE`, `DEFAULT`, `CARRY`, `PICK`, or `KEEP`. Do not ask for an opaque
   ID, a track code, a round number, or a value that the app knows. Carry the
   caller's context into the action. If a human coder would reject the
   interaction as unnecessary, stop and simplify it before you continue.
   Apply the UX contract below: field provenance, typed targets, the action
   registry, and the copy catalog. Record the classification in the PR for
   each new field or step.
11. **Model.** Do this step when the change touches a modeled action, a
    property, or a mapped file. `specs/tla/mapping.json` lists the mapped files.
    Update the TLA+ model or the trace mapping in the same PR. Run
    `scripts/formal/check.sh`. A requirement change also updates the Z3 model in
    `specs/requirements/`; see "Requirement changes". A new pure function
    with a `must` invariant needs a proof, a model, or a recorded reason.
    Add a new proof to `specs/verification/map.json` (MSW-134). Skip this step for other changes.
12. **Self-review.** Read the touched code and its callers, not only the diff.
    Look for invariant, anonymity, error path, timezone, idempotency, secret,
    path safety, and unnecessary user burden defects. Record the review for
    `standard`/`full` ceremony. Then run the review loop (below) for those
    tiers, and the refactor and standards loop (below) for every batch.
13. **Check.** `scripts/check.sh`. Fix everything; do not weaken tests.
14. **Merge.** Squash merge the batch from the main checkout with
    `./bin/project worktree finish ...`. Record evidence for every issue.
15. **Export.** `./bin/project export` and commit the ledger dump with the code.

## Basic sanity pass (every UI change, before review)

A reviewer looks at the built app, not only at fixtures, and records the result
in the PR. These are the defects that reached the owner by hand and should
never have (2026-11-29): a blank window, a raw Discord id on screen, duplicated
error sentences, a button that did nothing, a sidebar that scrolled away, an
impossible value list, an upload that failed with no reason.

Open the real app (`pnpm tauri dev`, or the built bundle) with an empty profile
and walk the path the change touches. Check each line and paste the result in
the PR:

1. First launch shows guidance, never an error; a restart keeps the event.
2. Every button in the flow does something visible: native dialogs open,
   pickers open, the primary action moves the flow on.
3. No opaque value is shown or typed: no Discord id, user id, track code or
   round number where the app already knows it. `rg` the view for `id=` and
   for a snowflake-shaped string.
4. No message repeats its own heading, and every error names the cause and the
   fix once. Grep the copy for a sentence that also appears as a `<strong>`
   heading in the same block.
5. Every notice that names a control carries that control next to the text.
6. No control offers a value the system cannot accept (above the real limit, a
   type the event does not use), and a form lets the person type a number.
7. Long values (ids, paths, titles, URLs) wrap or truncate without covering a
   neighbouring control; scroll the page to the bottom and confirm the shell
   (sidebar, topbar) stays put.
8. A confirmation (toast) leaves after a few seconds or on navigation; an
   error stays until dismissed.
9. A count or limit is described as "up to" when the final number is not
   known yet.
10. After the change, run `scripts/app-smoke.sh` (automated version of 1, 2,
    3, 5, 6, 7 and 8) and say whether it ran.

A UI change that fails any line is not ready for the design waves. The waves
check craft; this pass checks that the thing works at all.

## Worktree hygiene

After a feature merges, remove its worktree and branch in the same session:

```bash
./bin/project worktree finish MSW-### --yes
git worktree prune
```

A branch whose PR is merged is deleted; a branch left behind is a review
burden and a source of stale screenshots. `scripts/worktree-clean.sh` lists
every worktree outside the main checkout with its branch, its PR state, whether
its content is in `origin/main`, and its dirty count. It removes a worktree
only when its branch has no open or closed-unmerged PR, its content is already
in `origin/main`, and the tree has no uncommitted tracked changes. The dry run
is the default:

```bash
scripts/worktree-clean.sh          # list the worktrees and the planned action
scripts/worktree-clean.sh --yes    # remove the safe ones, then prune
```

The cleaner never removes the main checkout, never deletes a branch on
`origin`, and never deletes a branch that is not merged. Never delete a
worktree with uncommitted work; commit or record it first.

## Requirement changes

An agent must update the formal model in `specs/requirements/` before it adds
a PRD requirement in the modeled scope or changes one. The same rule applies
to an `EVENT_SETTINGS` row, a decision, or a Gherkin scenario in the modeled
scope. Then run `scripts/requirements-check.sh`.

The modeled scope is the fill-in, leave, handoff, and scheduling rules. The
pilot has 23 formalized scenarios from 22 source scenarios. The other scenarios are
outside the modeled scope.

- A contradiction, an unsatisfiable scenario, a missing entailment, an
  unsatisfiable premise, a rule without a necessity witness, or a coverage gap
  blocks the change.
- The natural-language source wins. The formal model is a reviewed
  formalization. A stale model is a defect.
- The model change is reviewed like a test. The reviewer reads the rule
  formula, the kind, the source links, and the scenario links.
- A rule has a stable id, a source link, a Z3 formula, and a paraphrase in
  ASD-STE100. A scenario links the rules that it exercises.
- Add the natural-language change, the model change, and the generated report
  in the same PR.
- The trusted gap is in `docs/FORMAL_METHODS.md`. A wrong or incomplete model
  can miss a contradiction. Review and source links are mandatory.

## UX contract

D-079 makes friction a code-level contract, not a review opinion. It covers
host and participant flows.

- Every user-facing field declares provenance: `user`, `derived`, `default`,
  `carried`, or `picked`. Only `user` and `picked` fields may render an
  input. A `derived`, `default`, or `carried` value renders read-only or not
  at all.
- Every command and action carries a typed target. No form asks for a track
  code, a round number, an opaque ID, or a value that the app knows.
- Every action is a typed registry entry: target, precondition, label,
  irreversibility, confirmation or undo, and handler. Do not dispatch on a
  free string.
- Every host and participant message lives in a copy catalog with typed
  variables. Use Discord `<t:...>` timestamps. A test forbids raw epochs,
  opaque IDs, and implementation words.
- An action-agreement test checks that an action the UI enables succeeds and
  an action the UI disables is refused or absent.
- Three scripted flows have step bounds: setup to Round 1, fill-in assignment,
  and reveal. A step regression fails.
- The gate blocks: a known-value field, an unhandled primary action, an
  enabled action that the engine refuses, a raw timestamp or opaque ID in
  copy, a missing provenance, or a step-bound regression. Accessibility stays
  in the existing Playwright and manual gate. No axe gate exists yet.
- Do not build a general React crawler or a hand-maintained task model. Use
  types, props, the registry, action-agreement tests, and scripted flows.
- Before the first real event, run one 5-user think-aloud. Record the findings
  and the fixes.
- Delete the checks when D-075 applies: a reviewer finds the same defect class
  while the checks pass, maintenance exceeds 30 minutes per UI change, or CI
  exceeds 2 minutes.

The UX review iterates. After each simplification wave, run fresh critical
host, participant, settings, and interaction audits. Fix every `must-fix` and
re-capture. Stop only when two consecutive fresh rounds find no `must-fix` and
no D-077 or D-079 violation, every `should-fix` is fixed or accepted with a
recorded reason, and the 5-user think-aloud is complete. A repeated defect
class is a process failure, not a pass.

## Ceremony

| Tier | Use | Required |
|---|---|---|
| `light` | docs, chores, one-line fixes | issue + verification |
| `standard` | normal feature/bug | scenario + tests + self-review + review loop |
| `full` | schema, scheduling invariants, anonymity, security, irreversible data | design note + review loop + rollback/restore evidence + formal evidence (`scripts/formal/check.sh` output, or a note that no modeled action changed) + requirement consistency evidence (`scripts/requirements-check.sh` output, or a note that no requirement changed) |

The default is `light`; raise it deliberately for `full` work. The tracker's
status gates still exist.

## PRD gate and `--force`

The tracker tool has a PRD sign-off gate. This project does not use it
(D-021). `tools/project` has no configuration flag that turns the gate off, so
`worktree new` and `worktree finish` refuse to run without `--force`. Pass
`--force` with this exact reason:

```bash
./bin/project worktree new MSW-### --as-agent <name> \
  --force --reason "D-021: no PRD sign-off gate"
./bin/project worktree finish MSW-### --yes --as-agent <name> \
  --force --reason "D-021: no PRD sign-off gate"
```

`--force` waives the PRD sign-off gate. For `worktree new`, `--force` also
skips the claim and WIP checks. For `worktree finish`, `--force` does not skip
the review status, the resolved review, or the evidence check. Before you use
it, make sure that you claimed the issue and that the issue is in the correct
status. Do not use `--force` for any other reason.

## Batch PRs

CI is the main wait. Batch related work into one PR.

- A batch is 3–6 related issues or one milestone slice. One batch is one
  worktree, one branch, one PR, and one CI run.
- Claim every issue before you start. Use the first issue for `worktree new`;
  work the rest in the same worktree.
- The PR body lists every issue key and the evidence for each one.
- The PR body records the standards pass: each round, its findings, the fixes
  or accepted reasons, and the final two clean rounds for `standard` and `full`
  work, or the single pass for `light` work.
- Close each issue after the merge with the same squash commit. Record one
  review for each `standard` or `full` issue. A shared review file can cover
  the batch, but the tracker needs a review record for each issue.
- Do not batch unrelated risky changes. Security, schema, and UI changes can
  share a batch only when they serve one outcome.
- A batch may delete or retire a formal artifact in the same PR. Keep the
  product build independent.

## Issue rules

- One issue = one observable outcome. No epic/story/task ladder; use hierarchy.
- New idea → new `triage` issue. Never absorb scope silently.
- A parent is a container; do not close it automatically when children finish.
- No issue is `done` without evidence: a test run, merge commit, or explicit
  verification recorded in the tracker.
- Do not hand-edit `.project/project.db` or generated ledger files. Use the CLI.
- One writer per issue. If two agents need the same file, split the issue.

## Git

- Trunk-based, short-lived branches; one worktree per batch or issue.
- Conventional Commits: `feat:`, `fix:`, `test:`, `docs:`, `chore:`,
  `refactor:`, `perf:`, `build:`, `ci:`.
- Keep commits small and reviewable; no drive-by refactors.
- Never commit secrets, `.env`, `.project/`, `worktrees/`, `target/`, or
  `node_modules/`.
- Do not rewrite published history or force-push `main`.

## Review

- **Plan review:** one fresh adversarial review of the PRD/specs before
  implementation. Fix must-fixes; record it; no formal sign-off gate.
- **Issue review:** use the review loop below. It covers `standard` and `full`
  issues. Focus on anonymity, scheduling, schema, security, and file handling.
- Reviewer reads the touched code and its callers, not only the diff. Reviewer
  looks for contradictions, untestable claims, anonymity leaks, missing error
  paths, silent auto-advance, duplicated truth, a stale requirement model, and
  unnecessary user burden.

## Review loop

Every `standard` and `full` issue gets an independent review before the merge.
The reviewer roles depend on the ceremony tier:

| Work | Reviewer roles |
|---|---|
| `standard` | correctness; standards/refactor |
| `full` | correctness; invariants and anonymity; security; standards/refactor |
| UI work (any tier) | the three waves in `docs/UI_REVIEW.md`: visual design, UX and copy, accessibility; plus the human checkpoints in "Human in the loop" in `docs/UI_REVIEW.md` |

The `standards/refactor` role uses the Audit mode of
`ai-rules/skills/simplicity/SKILL.md`. It starts after the correctness review
is clean.

Procedure:

1. Start one fresh subagent for each role. A reviewer has no memory of the
   work.
2. Give each reviewer the diff, the touched code, the callers, the issue, and
   the relevant rules files.
3. Do not give the reviewer your conclusions, your self-review, or your
   explanation of the change.
4. The reviewer checks bugs, security, real load, risky code without a test,
   slow paths, and what to cut.
5. A code finding has this format:
   `severity | file:line | what | why | fix | consequence` in
   `ai-rules/SIMPLICITY.md`. The severity is `must-fix`, `should-fix`, or
   `nit`. The UI waves keep the format in `docs/UI_REVIEW.md`.
6. Fix every `must-fix`. Fix a `should-fix` or record the reason to keep it.
7. Start a new fresh review of the new diff. Do not reuse a reviewer.
8. Stop when no `must-fix` remains.
9. After three rounds with a `must-fix` still open, stop and escalate to the
   human.

The reviewer ends with a verdict: `ship`, `fix first`, or `do not ship`.

Every review includes a simplification pass. The reviewer asks what can be
removed, derived, defaulted, carried, or picked. A flow that asks for a known
value, an opaque ID, a track code, or a round number is a must-fix. The
reviewer proposes the shorter flow, not only the defect. A review that finds no
simplification is valid only when it states that the flow is already minimal.

The UX and copy wave also checks the UX contract: field provenance, typed
targets, the action registry, the copy catalog, and the step bounds. A missing
provenance, a known-value field, an unhandled primary action, or a raw
timestamp is a must-fix.

Record the findings and the result in the tracker as one review record for each
issue. A batch can record one review file that lists all issue keys, but each
`standard` or `full` issue needs its own tracker record.

## Refactor and standards loop

This loop is part of every batch, not a separate phase. Run it after the
correctness review is clean. For `light` work, run it after the self-review.
Audit the changed area. Before a release, audit the whole repository.

`light` work gets one standards pass under the always-on rules in
`ai-rules/SIMPLICITY.md`. `standard` and `full` work repeat the loop until two
consecutive fresh rounds find no `must-fix` and no standards violation. A
repeated finding is a process failure.

The audit checks the code against:

- `ai-rules/SIMPLICITY.md`;
- D-077 and D-079 (flow simplification and the UX contract);
- D-080 (the UI review stop condition);
- the Rust, CSS, and lint standards (D-081 to D-083), when they land;
- `docs/generated/SHORTCUT_DEBT.md`;
- `docs/UI_REVIEW.md` and `scripts/formal/check.sh`;
- `scripts/requirements-check.sh` and `scripts/design-check.sh`.

A finding states what the code does, what goes wrong, how to fix it, and what
to remove, derive, simplify, or test. Rank each finding `must-fix`,
`should-fix`, or `nit`. Use the format in `ai-rules/SIMPLICITY.md`.

Fix every `must-fix` and every blocking violation. Fix a `should-fix` or
record the reason to keep it. Re-run all gates. For `standard` and `full`,
start a fresh reviewer. For `light`, run the pass yourself.

The loop adds no feature. Do not cut any never-cut item in
`ai-rules/SIMPLICITY.md`. Delete a proof only under D-075. Delete any other
rule or artifact only with a recorded reason and a linked issue. Record each
round and its evidence in the tracker.

The correctness review stops at one clean round. For `standard` and `full`,
this loop continues until two consecutive clean rounds. The three-round
escalation rule above still applies. For UI work, D-080's two fresh UX rounds
and the think-aloud also apply.

## Handoff

End a session with:

```bash
./bin/project session end \
  --summary "what changed" \
  --handoff "what the next agent needs to know" \
  --next-issue MSW-###
```

A fresh agent must be able to resume from the tracker, the ledger, and the
docs without reading chat history.

End the handoff with one line:

```text
skipped / not checked / risk: ...
```

State what you did not do, what you did not verify, and the risk that remains
(`ai-rules/SIMPLICITY.md`).

## Stop rule

Stop asking questions when the next answer cannot change the plan. Record the
decision, update the spec, and move on. If a question is genuinely blocking and
researchable, create a spike with a timebox instead of guessing.
