# Monsquaz Swap — agent entry point

Monsquaz Swap is a cross-platform desktop host for anonymous, Discord-native
music-swap events ("exquisite corpse" albums). The host runs a Tauri app that
embeds a Discord bot; participants join by submitting a seed track, receive
tracks they have never worked on, edit and submit them, and learn who made what
only at the reveal.

This file is a router. Detailed rules live in `ai-rules/`.

## Orientation order

1. This file.
2. `ai-rules/WORKFLOW.md` — the working loop and issue/worktree rules.
3. `ai-rules/STE.md` — the specification language (ASD-STE100).
4. `ai-rules/DOMAIN.md` — glossary, invariants, state machines.
5. `ai-rules/ARCHITECTURE.md` — process model, crates, ports/adapters.
6. `ai-rules/TESTING.md`, `ai-rules/GHERKIN.md`, and `ai-rules/CLI.md` — how to
   prove behaviour and where the commands live.
7. `ai-rules/SIMPLICITY.md` — code simplicity, the review finding format, and
   the `shortcut:` convention.
8. `specs/requirements/` — the formal requirement model and
   `scripts/requirements-check.sh`.
9. `ai-rules/DESIGN.md` — the deterministic design policy, the Refract gate,
   and how to change a locked rule.
10. `ai-rules/RELEASES.md` — versioning, tags, GitHub Releases, signing status.
11. `ai-rules/DECISIONS.md` — the decision log, generated from the tracker.
    Read D-117, D-118, and D-119 first: they re-decide earlier rules. D-116
    makes Round 1 a normal round. D-113 and D-114 set what participants see.
12. `ai-rules/skills/` — the shared agent skills (simplicity, formal
    verification, design review, STE writing).
13. `project` (`./bin/project`) — the SQLite issue tracker, the only decision
    source, evidence, and append-only ledger. It is not the PRD; the PRD is
    hand-written.
14. The issue you are working on, its notes, and linked docs.

## Non-negotiable invariants

1. **No repeat, ever.** A participant may never work on the same track twice.
   A claim/receipt, a submission, and a claim-then-skip all count as "seen".
   A pre-claim skip or expired offer does **not**. Seed ownership is a separate
   own-track exclusion.
2. **No own track.** A participant is never assigned the track they seeded.
3. **Anonymity until reveal.** Participant-facing surfaces must not expose the
   seed owner, any contributor identity, the original track title, comments, or
   the assignment matrix before the host triggers the reveal.
4. **Discord is transport, not storage.** Download attachments on receipt,
   store bytes locally, and never forward a Discord CDN URL.
5. **No silent auto-advance.** Deadlines trigger reminders and host alerts, not
   automatic transitions. The host decides. The only exception is the host's
   auto-skip opt-in (D-117, D-120), in rounds mode and in queue mode.
6. **Files never travel through IPC.** The UI receives opaque IDs and preview
   URLs, not bytes or absolute paths.
7. **Secrets never leak.** The bot token lives only in the OS keychain and the
   bot process memory; never in the UI, logs, SQLite, or git.
8. **UTC in the database, local in the UI.** Use explicit IANA timezones.

Process rules (one writer per issue and per database, no hand-edited tracker
DB) are in `ai-rules/WORKFLOW.md`.

## Commands

```bash
# tracker / workflow
./bin/project status
./bin/project next
./bin/project issue show MSW-###
./bin/project issue claim MSW-### --as-agent <name>
./bin/project worktree new MSW-### --as-agent <name>             # first batch issue
./bin/project worktree finish MSW-### --yes --as-agent <name>    # from main checkout
./bin/project decision add --title "..." --decision "..."        # then: decision export

# app
pnpm install
pnpm tauri dev
pnpm tauri build
pnpm --dir ui test
pnpm --dir ui build   # before cargo test on a clean checkout
cargo test --workspace
cargo run -p swap-sim --bin endgame-matrix -- --smoke   # PR matrix
cargo run -p swap-sim --bin endgame-matrix -- --full    # before a release
scripts/check.sh
scripts/app-smoke.sh      # real built app via tauri-driver, clean first launch (Linux)
scripts/app-smoke.ps1     # the same smoke on Windows (CI: Tauri smoke job)
scripts/worktree-clean.sh  # list stale worktrees; --yes removes the safe ones
scripts/design-check.sh   # Refract + contrast + focus + token policy
scripts/mutants.sh --check         # mutation scope (cargo-mutants 27.1.0)
scripts/requirements-check.sh     # Z3 requirement consistency gate
scripts/miri.sh --all             # undefined behaviour (Miri, pinned nightly)
scripts/kani.sh                   # bounded panic, overflow, bounds proofs
scripts/kani.sh --mutations       # D-075: one broken variant per harness
scripts/fuzz.sh --check           # build the fuzz targets; --run fuzzes 60s each
scripts/loom.sh                   # exhaustive queue interleavings (Loom)
node scripts/ste-lint.mjs          # STE gate
node scripts/trace-scenarios.mjs --check  # Gherkin traceability gate
node scripts/shortcut-debt.mjs --check    # shortcut form gate
scripts/formal/check.sh            # TLA+ models (needs java)
scripts/formal/apalache.sh         # Apalache inductive invariants (pinned download)
crates/swap-plan-check/verus/conformance.sh  # Verus flat checker (dev-only)
```

The mutation, fuzz, formal, assurance, and full-matrix CI jobs are manual
(`workflow_dispatch`). Run them before a release (`ai-rules/RELEASES.md`).

Batch 3–6 related issues into one branch, one PR, and one CI run. Claim every
issue, create the worktree from the first issue, and work the rest in it. The
PR body lists every issue key. See `ai-rules/WORKFLOW.md`.

`src-tauri` embeds `ui/dist` at compile time. Run `pnpm --dir ui build` before
`cargo test --workspace` or `pnpm tauri build` on a clean checkout.

The `project` CLI holds issues, decisions, evidence, sessions, and the ledger.
It has no PRD gate; `docs/PRD.md` is hand-written and editable.
`ai-rules/DECISIONS.md` is generated: add the decision to the tracker, then run
`./bin/project decision export`. Never edit the file by hand.

## Specification language (ASD-STE100)

Use **ASD-STE100 Simplified Technical English** for every specification,
requirement, Gherkin scenario, event setting, test plan, runbook, CLI
instruction, and error message. `ai-rules/STE.md` owns the rules. The three
most important:

- One word, one meaning. Use the glossary in `ai-rules/DOMAIN.md`.
- Active voice, one instruction per sentence, at most 20 words (procedures)
  or 25 words (descriptions).
- Use `must` for mandatory behaviour and `can` for capability. Do not use
  `should`.

`node scripts/ste-lint.mjs` checks the mechanical rules (D-038).

The playful product voice is allowed in user-facing copy. It must not make an
instruction ambiguous.

## UI quality gate

A UI issue is not done until the visual evidence exists and the review waves
pass. `docs/UI_REVIEW.md` is the single owner of the screenshot matrix, the
states, the review waves, the human checkpoints, and the reject list.
`ai-rules/UX.md` owns the copy rules.

Every host and participant flow passes the simplification gate in D-077. No
flow may ask for an opaque ID, a track code, a round number, or a value that
the app already knows. The independent review includes a simplification pass.

Host and participant flows also follow the UX contract in D-079: field
provenance, typed targets, a typed action registry, a copy catalog with Discord
timestamps, action-agreement tests, and step bounds for the setup, fill-in,
and reveal flows. Accessibility stays in the existing Playwright and manual gate.
No axe gate exists yet; add it before you claim it. The campaign runs until
two consecutive fresh rounds find no must-fix and no D-077 or D-079 violation,
and every should-fix is fixed or accepted with a reason (D-080). For
`standard` and `full` work, the
refactor and standards loop in `ai-rules/WORKFLOW.md` runs after the
correctness review and stops after two consecutive clean rounds. `light` work
gets one standards pass under the always-on rules.

## Simplicity and review

`ai-rules/SIMPLICITY.md` owns code simplicity. Scope first: list callers,
tests, fixtures, config, exports, and data risk before you specify. Take
the first rung of the ladder that fully works. Do not add an abstraction,
wrapper, config, or dependency that the task does not need. The never-cut list
is in SIMPLICITY.md: validation, data-loss handling, security, anonymity,
accessibility, a `must` requirement, and requested behaviour.

An independent reviewer reads the touched code and its callers, not only the
diff, and reports findings in the SIMPLICITY.md format. The handoff ends with
`skipped / not checked / risk: ...`.

Every `shortcut:` comment uses `shortcut: <limit>, <when to upgrade>`.
`node scripts/shortcut-debt.mjs --check` fails on a malformed shortcut or a
missing trigger.

## Definition of done

- The behaviour has a Gherkin scenario in `specs/features/` (or a recorded
  verification command for a chore).
- A test declares the scenario with `// scenario: <name>`, and the scenario
  has no `@pending` tag. A feature file that cucumber-rs runs counts as mapped
  in full and needs no per-test comment. `node scripts/trace-scenarios.mjs`
  passes.
- A failing test existed first, or the change is a docs/chore.
- New specifications follow `ai-rules/STE.md`, and `node scripts/ste-lint.mjs`
  passes.
- A change to a file in `specs/tla/mapping.json` updates the model or the
  mapping, and `scripts/formal/check.sh` passes.
- A change to a PRD requirement, EVENT_SETTINGS row, decision, or Gherkin
  scenario in the modeled scope updates `specs/requirements/`, and
  `scripts/requirements-check.sh` passes. A contradiction, an unsatisfiable
  scenario, a missing entailment, an unsatisfiable premise, a rule without a
  necessity witness, or a coverage gap blocks the change.
- A new pure function that carries a `must` invariant has a proof, a model,
  or a recorded reason. A new proof is in `specs/verification/map.json`
  (MSW-134).
- A change to a parser, a codec, or a synchronization primitive runs the
  matching assurance check and records the result: `scripts/miri.sh`,
  `scripts/kani.sh`, `scripts/fuzz.sh --run`, or `scripts/loom.sh`.
- For UI work, the basic sanity pass in `ai-rules/WORKFLOW.md` is recorded in
  the PR (real app, empty profile), then the UI quality gate passes with
  screenshots and review evidence.
- The worktree and branch are removed after the merge
  (`./bin/project worktree finish`, `git worktree prune`).
- No flow asks for a value the app already knows. The independent review
  includes the simplification pass.
- Every user-facing field declares provenance; typed targets, the action
  registry, the copy catalog, the action-agreement test, and the three flow
  step bounds pass the UX contract gate in D-079.
- For `standard` and `full` work, the refactor and standards loop is complete:
  two consecutive rounds found no `must-fix` and no standards violation, every
  `should-fix` is fixed or recorded, and the tracker has each round and its
  evidence. `light` work has one recorded standards pass.
- `scripts/check.sh` passes.
- The change follows `ai-rules/SIMPLICITY.md`: no unrequested abstraction,
  wrapper, config, or dependency; non-trivial logic has one small test.
- No `shortcut:` comment is malformed (`node scripts/shortcut-debt.mjs
  --check`).
- The handoff states what was skipped, what was not checked, and the remaining
  risk.
- The tracker has evidence and the issue is closed through the CLI.
- Docs and decisions are updated where intent changed. A decision goes into
  the tracker first; `ai-rules/DECISIONS.md` is regenerated from it.

## Where things live

| Path | Purpose |
|---|---|
| `ai-rules/` | project rules for humans and agents |
| `ai-rules/DECISIONS.md` | the decision log, generated from the tracker (`./bin/project decision export`) |
| `ai-rules/skills/` | shared agent skills; `.claude/skills/` and `.opencode/skills/` symlink here |
| `ai-rules/CLI.md` | command map, worktree, release, troubleshooting |
| `design/` | design policy, page matrix, baseline, Refract lock |
| `ai-rules/RELEASES.md` | versioning, tags, unsigned Windows, no updater |
| `docs/PRD.md` | hand-written product contract |
| `docs/EVENT_SETTINGS.md` | every event knob, its default and lock behaviour |
| `docs/ARCHITECTURE.md` | public system design |
| `docs/SETUP.md` | bot token, keychain, channel mapping, test DM |
| `docs/FORMAL_METHODS.md` | formal verification scope, tools, and maintenance |
| `specs/tla/` | TLA+ design models; `mapping.json` lists the code each model covers |
| `specs/requirements/` | finite Z3 requirement model, known-bad corpus, and gate tests |
| `docs/generated/` | generated reports (scenario coverage, requirement consistency, shortcut debt, status); not committed, CI uploads them as artifacts |
| `docs/RESEARCH.md` | evidence and sources behind the design |
| `docs/ROADMAP.md` | milestones and exit criteria |
| `specs/features/` | hand-written Gherkin, executable later with cucumber-rs |
| `fuzz/` | cargo-fuzz targets and seed corpus; a separate workspace |
| `crates/swap-core/` | pure domain; no I/O, no async, no Discord/Tauri |
| `src-tauri/` | Tauri shell and future app services |
| `ui/` | React/TypeScript host UI |
| `tools/project/` | tracker CLI and schema |
| `project/ledger/` | committed append-only ledger dump |
| `worktrees/` | external worktrees (`../MonsquazSwap-worktrees/`) |
