# Endgame simulation matrix — phase 1

> GENERATED FILE — run `cargo run -p swap-sim --bin endgame-matrix -- --full --doc docs/generated/ENDGAME_MATRIX.md`.

## Scope

Phase 1 covers the deterministic event matrix. It runs the real engine against an in-memory database and a virtual clock.
The matrix uses sizes 2, 3, 5, 8, 12, 20, and 40. Each cell runs twice with the same seed.
Phase 1 does not cover the incident tools. Phase 2 adds holes, rewind, outage, pause, round-length change, remove/alt link, co-host, host import, backups, and single-writer takeover.

## Matrix

| Size | strict | flex | strict-grp | flex-grp | strict-cap | flex-cap | flex-away | reminders | churn | auto-chain | async | async-window |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 2 | pass | pass | n/a | n/a | pass | n/a | pass | pass | n/a | pass | pass | pass |
| 3 | pass | pass | n/a | n/a | pass | pass | pass | pass | n/a | pass | pass | pass |
| 5 | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| 8 | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| 12 | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| 20 | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| 40 | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass |

## Cases

| Shape | Size | Seed | Result | Violations |
|---|---|---|---|---|
| classic_strict | 2 | `0x5EED000100000002` | pass | 0 |
| classic_flexible | 2 | `0x5EED000200000002` | pass | 0 |
| classic_strict_capped | 2 | `0x5EED000500000002` | pass | 0 |
| classic_flexible_away | 2 | `0x5EED000700000002` | pass | 0 |
| classic_reminders | 2 | `0x5EED000800000002` | pass | 0 |
| classic_auto_chain | 2 | `0x5EED000A00000002` | pass | 0 |
| async_waves | 2 | `0x5EED000B00000002` | pass | 0 |
| async_claim_window | 2 | `0x5EED000C00000002` | pass | 0 |
| classic_strict | 3 | `0x5EED000100000003` | pass | 0 |
| classic_flexible | 3 | `0x5EED000200000003` | pass | 0 |
| classic_strict_capped | 3 | `0x5EED000500000003` | pass | 0 |
| classic_flexible_cap | 3 | `0x5EED000600000003` | pass | 0 |
| classic_flexible_away | 3 | `0x5EED000700000003` | pass | 0 |
| classic_reminders | 3 | `0x5EED000800000003` | pass | 0 |
| classic_auto_chain | 3 | `0x5EED000A00000003` | pass | 0 |
| async_waves | 3 | `0x5EED000B00000003` | pass | 0 |
| async_claim_window | 3 | `0x5EED000C00000003` | pass | 0 |
| classic_strict | 5 | `0x5EED000100000005` | pass | 0 |
| classic_flexible | 5 | `0x5EED000200000005` | pass | 0 |
| classic_strict_groups | 5 | `0x5EED000300000005` | pass | 0 |
| classic_flexible_groups | 5 | `0x5EED000400000005` | pass | 0 |
| classic_strict_capped | 5 | `0x5EED000500000005` | pass | 0 |
| classic_flexible_cap | 5 | `0x5EED000600000005` | pass | 0 |
| classic_flexible_away | 5 | `0x5EED000700000005` | pass | 0 |
| classic_reminders | 5 | `0x5EED000800000005` | pass | 0 |
| classic_churn | 5 | `0x5EED000900000005` | pass | 0 |
| classic_auto_chain | 5 | `0x5EED000A00000005` | pass | 0 |
| async_waves | 5 | `0x5EED000B00000005` | pass | 0 |
| async_claim_window | 5 | `0x5EED000C00000005` | pass | 0 |
| classic_strict | 8 | `0x5EED000100000008` | pass | 0 |
| classic_flexible | 8 | `0x5EED000200000008` | pass | 0 |
| classic_strict_groups | 8 | `0x5EED000300000008` | pass | 0 |
| classic_flexible_groups | 8 | `0x5EED000400000008` | pass | 0 |
| classic_strict_capped | 8 | `0x5EED000500000008` | pass | 0 |
| classic_flexible_cap | 8 | `0x5EED000600000008` | pass | 0 |
| classic_flexible_away | 8 | `0x5EED000700000008` | pass | 0 |
| classic_reminders | 8 | `0x5EED000800000008` | pass | 0 |
| classic_churn | 8 | `0x5EED000900000008` | pass | 0 |
| classic_auto_chain | 8 | `0x5EED000A00000008` | pass | 0 |
| async_waves | 8 | `0x5EED000B00000008` | pass | 0 |
| async_claim_window | 8 | `0x5EED000C00000008` | pass | 0 |
| classic_strict | 12 | `0x5EED00010000000C` | pass | 0 |
| classic_flexible | 12 | `0x5EED00020000000C` | pass | 0 |
| classic_strict_groups | 12 | `0x5EED00030000000C` | pass | 0 |
| classic_flexible_groups | 12 | `0x5EED00040000000C` | pass | 0 |
| classic_strict_capped | 12 | `0x5EED00050000000C` | pass | 0 |
| classic_flexible_cap | 12 | `0x5EED00060000000C` | pass | 0 |
| classic_flexible_away | 12 | `0x5EED00070000000C` | pass | 0 |
| classic_reminders | 12 | `0x5EED00080000000C` | pass | 0 |
| classic_churn | 12 | `0x5EED00090000000C` | pass | 0 |
| classic_auto_chain | 12 | `0x5EED000A0000000C` | pass | 0 |
| async_waves | 12 | `0x5EED000B0000000C` | pass | 0 |
| async_claim_window | 12 | `0x5EED000C0000000C` | pass | 0 |
| classic_strict | 20 | `0x5EED000100000014` | pass | 0 |
| classic_flexible | 20 | `0x5EED000200000014` | pass | 0 |
| classic_strict_groups | 20 | `0x5EED000300000014` | pass | 0 |
| classic_flexible_groups | 20 | `0x5EED000400000014` | pass | 0 |
| classic_strict_capped | 20 | `0x5EED000500000014` | pass | 0 |
| classic_flexible_cap | 20 | `0x5EED000600000014` | pass | 0 |
| classic_flexible_away | 20 | `0x5EED000700000014` | pass | 0 |
| classic_reminders | 20 | `0x5EED000800000014` | pass | 0 |
| classic_churn | 20 | `0x5EED000900000014` | pass | 0 |
| classic_auto_chain | 20 | `0x5EED000A00000014` | pass | 0 |
| async_waves | 20 | `0x5EED000B00000014` | pass | 0 |
| async_claim_window | 20 | `0x5EED000C00000014` | pass | 0 |
| classic_strict | 40 | `0x5EED000100000028` | pass | 0 |
| classic_flexible | 40 | `0x5EED000200000028` | pass | 0 |
| classic_strict_groups | 40 | `0x5EED000300000028` | pass | 0 |
| classic_flexible_groups | 40 | `0x5EED000400000028` | pass | 0 |
| classic_strict_capped | 40 | `0x5EED000500000028` | pass | 0 |
| classic_flexible_cap | 40 | `0x5EED000600000028` | pass | 0 |
| classic_flexible_away | 40 | `0x5EED000700000028` | pass | 0 |
| classic_reminders | 40 | `0x5EED000800000028` | pass | 0 |
| classic_churn | 40 | `0x5EED000900000028` | pass | 0 |
| classic_auto_chain | 40 | `0x5EED000A00000028` | pass | 0 |
| async_waves | 40 | `0x5EED000B00000028` | pass | 0 |
| async_claim_window | 40 | `0x5EED000C00000028` | pass | 0 |

## Assertions

- No repeat ever: a seen pair never appears in a later offer.
- No own track: no assignment row gives a person their seed, and every claim rechecks the owner.
- Plan policy: every active person has the turns that the strict, flexible, capped, or away rule requires.
- Plan coverage: every planned turn has an assignment row, or a named leave gap.
- Custody: at most one active track per person and one active person per track.
- Reveal: only the host action reveals, no active assignment remains, and every track has a title or the host fallback.
- Anonymity: no pre-reveal message names a person, a user id, a title, or a comment, and every participant view stays closed.
- Outbox: every delivery is terminal or sent once; a second drain sends nothing.
- Deadlines: round deadlines, offer claim windows, and fill-in claim and edit windows match the settings; quiet hours suppress a reminder.
- No silent auto-advance: a worker tick never changes the event state or the round count, and an async release never changes the event state.

## Coverage

- Fill-in appointment, leave, and restore run at sizes 5, 8, 12, 20, and 40.
- The automatic chain opens a host decision at sizes 2 and 3. It exercises a fill-in turn at sizes 5 and larger.
- Group plans run at sizes 5 and larger. Sizes 2 and 3 are n/a because a group plan needs at least two groups.
- A handoff cap below the plan runs at sizes 3 and larger. Size 2 is n/a because one exchange round cannot exceed a cap of one.
- Async release waves and claim windows run at sizes 2 and larger.

## Seeds

Each cell uses one seed: `0x5EED000000000000 ^ ((shape index + 1) << 32) ^ size`. Each seed runs twice and the outcome digest must match.

## Result

Cases: 77. Passed: 77. Failed: 0. Harness errors: 0. Determinism failures: 0.

## Product defects fixed

- The fill-in decision alert now reaches the host. The alert key was not the open decision id, so the worker dropped the alert as stale. The `classic_auto_chain` cells exposed the defect.
- A fully capped flexible event now opens a round with zero offers. The event opens an empty round only when flexible participation has no remaining capacity. The `classic_flexible_cap` cells exposed the defect.

Zero invariant violations.
