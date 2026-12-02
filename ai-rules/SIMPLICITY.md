# Simplicity

This file owns code simplicity, the code review finding format, and the
`shortcut:` convention. It adapts the Ponytail rules (MIT, copyright (c) 2026
DietrichGebert, <https://github.com/DietrichGebert/ponytail>) to this project.
The ladder below is the project form of the always-on lean-ctx ladder. If a
rule here conflicts with a project invariant, decision, or formal rule, the
project rule wins.

D-077 and D-078 own user-facing flow simplification. This file owns code
simplicity. Both use the same principle: write only what the task needs.

## Scope first

Read the task and the code that it touches. Before you write a specification or
code, list:

- every caller of each function or command that you change;
- the tests and fixtures that the change reaches;
- the config, exports, migrations, and generated files that must change;
- the data that the change can destroy, expose, or leave inconsistent;
- the participant-visible surface that the change can alter before the reveal.

That list is the scope. A feature that nobody requested is not scope. Read the
full flow before you choose the smallest solution.

## The smallest complete change

Take the first option that fully solves the task:

1. **Skip.** Does the change need to exist? Drop unrequested features,
   options, and flexibility. Name what you dropped in one line.
2. **Reuse.** Use the helper, component, service, or pattern that already
   exists. Follow the surrounding code.
3. **Standard library or platform.** Use the language standard library or a
   native platform feature. A house component beats a native widget.
4. **Installed dependency.** Use it. Do not add a dependency for a few lines.
5. **One line.** Write one line when a reader understands it at a glance.
6. **Minimum.** Write the least code that fully works.

- Finish every part that the task needs. The callers, tests, fixtures, and
  migrations that the change breaks are part of the change.
- Do not add an abstraction, wrapper, type conversion, option, config, or
  "for later" code that nobody requested. Deletion beats addition. Keep values
  in the form that the platform gives you.
- Keep the layers, interfaces, and conventions that the codebase already has.
- Once you know the full scope, the shortest working diff wins. A one-liner
  that needs decoding is not short.
- Write a comment only for a "why" that the code cannot show. One line.
- Between two options of equal size, take the one that is correct on edge
  cases.
- Use the error handling and validation that already exists. Do not invent a
  new error type for one call site.

## Bug fixes and moved code

- Before you edit a function, grep every caller. Fix the root cause once in the
  shared code. Do not patch each symptom.
- Code that you move, merge, or extract keeps its validation, error handling,
  and tests.
- Add a regression test that fails on the old code for every bug fix
  (`ai-rules/TESTING.md`).

## Tests

New non-trivial logic leaves one small test. Non-trivial means a branch, a
loop, a parser, money, security, anonymity, scheduling, persistence, or a new
script or app. A trivial rename or copy needs none. Use the lowest layer that
proves the behaviour (`ai-rules/TESTING.md`).

## Never cut

Do not remove or defer:

- validation at a trust boundary;
- error handling that prevents data loss;
- security and the anonymity invariants in `AGENTS.md`;
- accessibility;
- a `must` requirement or a formal rule;
- the behaviour that the task requests.

A shortcut is not a reason to cross this list.

## Shortcuts

When you keep a known limit on purpose, write one comment directly above the
code:

```rust
// shortcut: one event per database, upgrade when two events can run at once
```

The form is `shortcut: <limit>, <when to upgrade>`.

- `<limit>` states what the code does not handle.
- `<when to upgrade>` states the observable condition that requires the fix.
  Use a condition, not "later". Name a tracker issue when one exists.

A shortcut is forbidden when it touches any never-cut item above. Fix the code
instead.

`node scripts/shortcut-debt.mjs` writes `docs/generated/SHORTCUT_DEBT.md`.
The report is not committed (D-119). `node scripts/shortcut-debt.mjs --check`
fails on a malformed shortcut or a missing upgrade trigger. The report lists
the file, the line, the text, and the tracker key.

## Review

A code reviewer reads the touched code and its callers, not only the diff.

Check:

- bugs: wrong state, missing branch, broken caller, stale fixture;
- security: trust boundary, secret, path, injection, permission;
- real load: the event size, the number of participants, the file size, the
  retry count;
- risky code without a test;
- slow paths: an unbounded query, a full scan, a blocking call;
- what to cut: an unused abstraction, a duplicate path, a dead option.

Each finding has this format:

```text
severity | file:line | what | why | fix | consequence
```

- `severity` is `must-fix`, `should-fix`, or `nit`.
- `what` states what the code does now.
- `why` states the defect or the unnecessary cost.
- `fix` states the smallest correct change.
- `consequence` states what happens when the team skips the fix.

Rank the findings. End with a verdict: `ship`, `fix first`, or `do not ship`.

The UI waves keep the finding format in `docs/UI_REVIEW.md`. The
simplification lens in D-077 is part of every review.

## Audit

An audit covers the changed area after the correctness review. Before a
release, it covers the whole repository. Map the entry points and the data flow
first. Use the project gates as evidence: the invariants in `AGENTS.md`,
`scripts/formal/check.sh`, `scripts/requirements-check.sh`,
`scripts/design-check.sh`, and the tests. Report the same finding format,
ranked "fix this first". Do not report a style preference as a must-fix.

## Handoff

End every task with one line:

```text
skipped / not checked / risk: ...
```

State what you did not do, what you did not verify, and the risk that remains.
Use "none" only when it is true.
