# Status — Monsquaz Swap

> <!-- GENERATED FILE — edit project.db via tools/project/cli.py; do not edit by hand. -->

**PRD:** draft v1  
**Blocked issues:** 16 · **Ready leaves:** 8  
**Open PRD questions:** 0 (0 high) · **Open reviews:** 10 · **Human queue:** 0  
**Stale scores:** 66

## Issues by status

| Status | Count |
|---|---|
| Triage | 49 |
| Research | 0 |
| Specification | 0 |
| Ready for implementation | 10 |
| Implementation | 7 |
| Reviewing | 0 |
| Testing | 0 |
| Merging | 0 |
| Done | 86 |
| Cancelled | 0 |
| Duplicate | 0 |

## Next actionable

| Rank | Key | Title | Status | Bucket |
|---|---|---|---|---|
| 1 | `MSW-029` | Release pipeline v0.1.0 draft | ready | 6 |
| 17 | `MSW-044` | Delivery transport dedupe | ready | 1 |
| 24 | `MSW-100` | New design-gate rules | ready | 1 |
| 25 | `MSW-101` | Engine-generated demo fixtures | ready | 1 |
| 26 | `MSW-102` | App shell: lifecycle nav, status chip, wordmark | ready | 1 |
| 27 | `MSW-103` | Mission control: queue-first layout | ready | 1 |
| 28 | `MSW-104` | Redesign setup, participants, planner, reveal, audit, settings | ready | 1 |
| 52 | `MSW-131` | Formal: fill-in chain and leave/restore model | ready | 1 |

## Open reviews

| ID | Scope | Subject | Round | Score |
|---|---|---|---|---|
| 55 | test | E2E foundation and simulator | 1 | 8/7 |
| 62 | issue | Independent review of PR #63 | 1 | ?/8 |
| 63 | issue | Independent review of PR #63 | 2 | 9/8 |
| 64 | issue | Independent review of PR #63 | 3 | 9/8 |
| 65 | issue | Independent review of PR #63 | 4 | 9/8 |
| 66 | issue | Independent review of PR #63 | 5 | 9/8 |
| 67 | issue | Independent review of PR #63 | 6 | 9/8 |
| 68 | issue | Independent review of PR #63 | 7 | 9/8 |
| 78 | design | MSW-138 fill-in interaction pre-review | 1 | ?/8 |
| 90 | issue | Independent review of PR #82 (round 1) | 1 | 4/8 |

## Last session

- Agent: agent
- Started: 2026-11-24 22:15:05 · Ended: 2026-11-24 22:15:05
- Summary: Spec-first scaffold: Tauri shell, Rust core invariant, hand-written PRD/settings/research/architecture, 12 Gherkin features, tracker, CI, and GitHub Release pipeline.
- Handoff: Start with MSW-002 (cucumber-rs harness) and MSW-012 (state machines/seen ledger). Read AGENTS.md, ai-rules/STE.md, ai-rules/DOMAIN.md, and docs/EVENT_SETTINGS.md first. Async is fully decided: no groups, global queue + diversity, 24h claim, two waves, exposure completeness, anti-loop protection.
