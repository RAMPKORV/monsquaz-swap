# Decision log

> GENERATED FILE. Do not edit it by hand. The tracker is the only decision
> source. Add a decision with `./bin/project decision add`, then run
> `./bin/project decision export` (or `./bin/project export`) to write this file.

A later decision supersedes an earlier one. A full supersession sets the
**Status** line. A partial supersession is an **Amended** note under the entry.
D-117, D-118, and D-119 are the owner's re-decisions after the 2026-12 audit.
They supersede every earlier entry that conflicts with them, also when the
entry has no link.

## D-001 — Tauri 2 + Rust backend + React/TS UI

**Status:** accepted. **Decided by:** hand-written log.

**Context:** cross-platform desktop host with an embedded Discord bot, SQLite, and local files; solo developer; Rust preferred.

**Decision:** Tauri 2.12, Rust for all core logic, React 19 + TypeScript for the UI. No Electron.

**Consequences:** small installers, one runtime, native Rust bot; three WebView engines and Linux WebKitGTK packaging must be tested. The UI is TS, but no Node runtime ships.

**Rejected:** Electron (100 MB Chromium, no Rust), Tauri + Node sidecar (two runtimes), Leptos/Yew UI (slower UI velocity, smaller ecosystem).

## D-002 — Twilight 0.18 for Discord

**Status:** accepted. **Decided by:** hand-written log.

**Context:** need guild slash commands, buttons/modals, DM attachments/history, rate limits, and current API models; stable and testable.

**Decision:** Twilight 0.18, with a thin interaction adapter and pure domain handlers.

**Consequences:** ~1–2 days of command plumbing; plain-data events make fixtures easy; no macro framework.

**Rejected:** Serenity 0.12 + Poise (older API, no current CV2/file-upload models), Serenity `next` (unreleased).

## D-003 — rusqlite (bundled) + migration ladder

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** rusqlite with bundled SQLite, single writer behind a mutex, `spawn_blocking`, WAL, `user_version` migrations.

**Consequences:** no external SQLite, easy in-memory tests, no async DB tax; no SQL over IPC.

**Rejected:** sqlx (MSRV/async complexity), tauri-plugin-sql (SQL in the frontend), an ORM (premature).

## D-004 — DM-first, claim-first delivery; no privileged intents

**Status:** accepted. **Decided by:** hand-written log.

**Context:** Discord interaction tokens die in 15 minutes; ephemeral attachments are GC'd; DMs to the app are exempt from `MESSAGE_CONTENT`; a bot can recover a DM channel with `POST /users/@me/channels`.

**Decision:** offers are DMs with buttons; the file is sent only after Claim; submissions are DM attachments (slash-command fallback). Intents: `GUILDS` + `DIRECT_MESSAGES` only.

**Consequences:** claim-first protects the seen ledger; DM backfill is possible; DM-closed users need a private-thread fallback. No prefix commands.

**Rejected:** ephemeral-only delivery (not durable), prefix commands (privileged intent), forwarding CDN URLs (leaks identity/expiry).

## D-005 — SQLite + local files; Discord is not storage

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** SQLite holds state/credits; files live in a user-chosen library folder; attachments are downloaded immediately.

**Consequences:** offline-capable, auditable, portable; the host must back up; 20 MiB bot redistribution cap.

**Rejected:** Discord CDN as the system of record, a hosted server.

## D-006 — Anonymous by default, with explicit boundaries

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** owners/titles hidden until reveal; opaque track codes; outbound filenames strip holder/version; group membership hidden; skips host-only; public progress aggregate-only.

**Consequences:** host and platform admins can still see; small events cannot be perfectly anonymous. Disclose.

**Rejected:** public matrix by default, real names in filenames, public skip lists.

## D-007 — Seen ledger is the core invariant

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** append-only `(track, participant)` ledger; claim/receipt, submit, and claim-then-skip count; pre-claim skip/expiry does not; owner seed is a separate own-track exclusion. It persists across groups, fill-ins, leaves, and replans for the event's lifetime.

**Consequences:** every scheduling operation validates against it; never relax it to rescue a slot; retire or hold instead.

## D-008 — Classic scheduling: randomized partial Latin rectangle

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** row-by-row perfect matching, seeded and canonical; no own track, no repeat, one per person/track per round; N-1 default with a warning above 12 participants; host can cap.

**Consequences:** commit-reveal is possible; groups are a layer over the same primitive.

**Rejected:** bare cyclic shift (predictable), pure greedy (dead-ends).

## D-009 — Async: per-person queue, configurable dispatch

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** one claimed track per person; claim-first; deficit-ordered hybrid default, with strict queues and an opportunistic pool as advanced options; completeness default on; one daily release window; releases changeable (future shifts, claimed fixed).

**Consequences:** good throughput and fairness; async group migration remains an open decision; no fixed future schedule to seal (seal policy + transcript).

**Rejected:** barrier-only async (wait), unbounded opportunistic pool (fast-pair clustering).

**Amended:** Superseded in part. D-024 closes the group-migration question: async has no groups and no migration.

## D-010 — Host control at deadlines; no silent auto-advance

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** soft deadlines, reminders, at-deadline prompt, host decision; automatic skip only if explicitly configured and disclosed. Extensions +1/+6/+12 with the first auto-approved up to 6h, max 2.

**Consequences:** the host is the bottleneck; the app must make decisions one-click and support a deputy/co-host.

## D-011 — Claim window 12h; expiry returns to pool

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** default 12h (host-set); unclaimed offers expire without "seen"; after two expiries auto-pause + host alert. A claimed file can be skipped (seen) and the participant may leave.

**Consequences:** timezone-friendly; requires an active claim action.

**Amended:** Superseded in part. The claim window default is 24h (D-025, D-033). The expiry policy is a preset setting (D-041). The default preset starts a 24h cooldown at the first expiry and pauses the participant at the second expiry. An expired offer does not return the track to the same person by default.

## D-012 — Groups: participants rotate, 5–12, K≈T/4

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** use the simulation lookup for group count; soft 5–12; rotate participants; swap every ~T/4 rounds (3–5 phases), with early swap if a group cannot fill; allow "exhausted" only with a warning; merge/re-split for repair; global-pool fallback for an infeasible phase.

**Consequences:** cross-pollination is the main measurable benefit; hidden group membership; the host sees A/B/C names.

**Rejected:** rotate both (not additive), exhaustion by default (often never fires), calendar-only strict phases.

**Amended:** Amended by D-089. Merge and re-split is also a rotation that the host can choose. Participants rotate stays the default, and with the default, plan generation never merges groups. Repair still merges when a phase is infeasible. Rotate both stays refused.

## D-013 — Fun score is host-only

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** a planning metric (social reach, variety, cross-pollination, momentum, fairness, freshness) with guardrails; never shown to participants.

**Consequences:** helps choose configurations; it is a proxy, not a judgment of music. The host can hide it.

## D-014 — Fill-ins: pool + converts + host picks; sequential offers

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** dedicated volunteers and auto-converted non-seeders; host can appoint a specific eligible person; sequential first-accept, 12h, max 3; shared handoff budget; marked in credits; can name if final.

**Rejected:** broadcast races, auto-assignment without consent, unlimited rescues.

**Amended:** Superseded in part by D-063, D-064, D-069, and D-070. Refined on 2026-11-28 by D-069 and D-070. D-069 changes "12h" to a 6-hour default claim window; the edit due time starts at claim. D-070 removes the 3-offer cap for a host-ordered list; the auto-chain keeps the 3-offer budget. D-050 and D-065 change "shared handoff budget" and "marked in credits": a tier-2 fill-in rescue is an extra turn outside the budget, and the badge marks the rescued turn, not the role.

## D-015 — Files: allowlist, no format changes, module-aware scrub

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** default modules+audio+zip; per-event allowlist; format changes forbidden; 20 MiB cap; external-link/host-import fallback; module-aware scrub with A/B render; untouched originals in a host vault; pack check is a hash report plus host review, never a false-positive rejection.

**Consequences:** arbitrary formats are accepted only if allowlisted; preview only for supported types; no perfect scrub guarantee.

## D-016 — Naming and storage

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** opaque track codes (for example `S7F3A`); `v#` = track version (`v1` is the seed); `R#` = round number only; host file name `v4.S7F3A.alice.it` (version, code, holder); outbound `S7F3A.it`; round folders + track history; SQLite maps them. Last holder names the track at final submission; fallback previous submitter.

**Rejected:** sequential/song numbers tied to submission order, holder names in outbound files.

**Amended:** Corrected on 2026-11-28. The original text used `R#` for the version, which conflicts with the round model (D-030). The detailed host file names and the round/track folders are not built. The code stores blobs by SHA-256 (`swap-files` `BlobStore`), and SQLite records the version, code, and holder. The reveal ZIP names files `{pos}_{code}.{ext}`.

## D-017 — Reveal: stream first, Discord second

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** host-triggered after the release stream; whole-server Discord reveal; presenter window with lineage, R1/final playback, credits, comments, fun stats; per-track layout host-configurable; Markdown+HTML runbook; schedule disclosed at reveal by default; comments attributed with host redaction; skips anonymous gaps by default.

**Consequences:** a delightful show; the app needs a presenter mode and export; no progressive elimination leaks.

## D-018 — Commit-reveal seal when the schedule is locked

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** bot posts a hash at lock; `/swap verify` recomputes at reveal; no file hashes public. Classic seals the schedule; async seals the policy + a hash-chained transcript. Replans create a new commitment and audit; max 2.

**Consequences:** proves policy adherence, not a fixed future async schedule.

**Amended:** Superseded in part by D-043. There is no replan cap. The reveal publishes `verify.txt`, and the bot offers `/swap verify`.

## D-019 — Releases: GitHub, Windows+Linux, unsigned, no updater, macOS deferred

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** GitHub Releases via Actions; Windows NSIS + Linux .deb/AppImage; no macOS until Apple signing is funded; Windows unsigned (SmartScreen warning documented); auto-update off in v1.

**Consequences:** simple and free; non-technical Windows users may hesitate at SmartScreen; no silent updates.

**Rejected:** Electron auto-update stack, paid signing now, macOS unsigned.

## D-020 — Licenses and privacy posture

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** code MIT; album content CC BY-NC-SA 4.0 by default; minimal data retention; participant export/delete; no telemetry; opt-in redacted diagnostics.

**Consequences:** community-friendly; hosts must publish a privacy note; no usage analytics.

## D-021 — Lean tracker, hand-written specs

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** SQLite tracker for issues/decisions/evidence/ledger; hand-written `docs/PRD.md`, `docs/EVENT_SETTINGS.md`, and `specs/features/`; lean TDD + worktrees; one plan review, no PRD sign-off gate.

**Consequences:** durable work memory without scaffold ceremony; specs are editable; the tracker remains the evidence source.

## D-022 — English, i18n-ready, WCAG AA

**Status:** accepted. **Decided by:** hand-written log.

**Decision:** English UI/bot copy in v1; externalized strings; localized dates/times; WCAG AA contrast and keyboard navigation.

**Consequences:** translation can come later without a rewrite.

## D-023 — ASD-STE100 for specifications

**Status:** accepted. **Decided by:** hand-written log.

**Context:** the product has many conditional rules (claim, skip, seen, group swaps, extensions). Ambiguous prose causes implementation and test mistakes.

**Decision:** use ASD-STE100 Simplified Technical English for the PRD, requirements, Gherkin, event settings, test plans, runbooks, CLI instructions, and error messages. Keep the playful voice for user-facing copy, but keep its instructions short and active.

**Consequences:** writers must use the glossary and short sentences; the specification reads less like marketing; automated linting can be added later.

**Rejected:** ad-hoc plain English (ambiguous), formal RFC 2119 prose only (does not control sentence structure or terminology).

## D-024 — Async has no formal groups

**Status:** accepted. **Decided by:** hand-written log.

**Context:** the async simulation compared a global queue, per-person soft migration, group barriers, generational queues, group-aware pools, and a global queue with a social-diversity objective.

**Decision:** async mode uses one global queue with a social-diversity objective. It does not use participant groups, migration, barriers, or reserved queues. Classic mode keeps groups. Optional genre/mood content tags can come later.

**Consequences:** simpler async state and less anonymity leak surface; social reach improves and repeat pairs decrease. Cross-group handoff is not a formal metric. The host cannot configure async groups.

**Rejected:** per-person migration (no makespan gain, +4–7h p95 wait, 10–12 points fewer cross-group handoffs), barriers (starvation), generational queues (supply lockup).

## D-025 — 24h claim window and two daily waves

**Status:** accepted. **Decided by:** hand-written log.

**Context:** the async simulation measured claim expiry and release timing.

**Decision:** the claim window is 24h with a 12h reminder. A daily release window uses two dispatch waves. The host can change the time. Unclaimed offers shift; claimed assignments keep their due date.

**Consequences:** 2–3 days faster events, 8–11h lower p95 wait, and 2–3% expired offers instead of ~10%. Participants get a full day to claim across timezones.

**Rejected:** 12h claim window (slower, more expiry), one wave per day (higher p95 wait), four waves (noise, no gain at N=40).

**Amended:** Amended by D-041. The claim reminder is a setting (6h, 12h, none, custom); 12h stays the default. D-042 sets the release time as wall-clock HH:MM in the host IANA zone.

## D-026 — Exposure completeness, with anti-loop protection

**Status:** accepted. **Decided by:** hand-written log.

**Context:** the seen rule says a claim/receipt counts as seen. A post-claim skip or a claimed deadline miss therefore removes the pair permanently. Full edit completeness is capped at ~93–95%. Full exposure (everyone receives every track) is achievable but takes months at large N.

**Decision:** "complete" means exposure. Async length is N-1 for 12 or fewer participants and 6–8 rounds above 12; the host can choose full exposure after seeing the duration. Do not loop forever on an unresponsive participant. Offer only to Ready participants. After an expired offer, never re-offer the same track to the same person in that event. Apply a host-configured strike/cooldown policy (recommended: 2 strikes auto-pause, 3 unresponsive) and report exposure gaps. Keep credits. A claimed deadline miss counts as seen.

**Consequences:** the event can finish without chasing people. Some participants will not receive every track; the gap report makes this explicit. Edit completeness is not a promise.

**Rejected:** edit-complete targets (impossible under the seen rule), infinite re-offers (harassment/loop), auto-removal (harsh), changing the seen rule (weakens the core invariant).

**Amended:** Superseded in part by D-041. Same-track re-offer after expiry is a setting: never (default), after cooldown, last resort, or host. The expiry policy is a preset: strike + cooldown (default), cooldown only, host review, or none.

## D-027 — No small-event warning and host-chosen large exports

**Status:** accepted. **Decided by:** hand-written log.

**Context:** a hard minimum would block private small events. Large album ZIPs can exceed the Discord limit.

**Decision:** do not enforce a minimum participant count and do not show a small-event anonymity warning; the rules state the limits. Large album and keepsake exports use the host-chosen delivery method; the default is a host-mediated neutral link.

**Consequences:** the host can run a 2-person event. The app does not protect the host from weak anonymity. The host must choose a safe link host and verify the file.

**Rejected:** a hard minimum, a mandatory warning, and a single fixed export channel.

## D-028 — Classic schedule strategy suite

**Status:** accepted. **Decided by:** hand-written log.

**Context:** a single randomized matching can produce generic squares and does not control repeated participant pairs. The host wants varied and balanced classic schedules.

**Decision:** the classic planner has three seeded strategies. `balanced` is the default. It uses min-cost matching with a penalty for participant pairs that already met, especially in the last two rounds. `random_matching` keeps the row-by-row perfect matching. `cyclic` builds a cyclic Latin square and permutes the rows, columns, and symbols. Cyclic falls back to matching when the roster does not have exactly one track per participant. All strategies are deterministic for the same canonical input and seed. The event setting `scheduler` selects the strategy. The default is `balanced`.

**Consequences:** the host can trade speed for social balance. Balance metrics are available for tests and future UI. The demo planner uses the same randomized shape instead of a bare cyclic shift.

**Rejected:** bare cyclic shift as the default (predictable), pure greedy (dead-ends), and one fixed algorithm for every event.

## D-029 — Lock the design scales

**Status:** accepted. **Decided by:** agent.

**Context:** The design gate started with locked core rules and advisory spacing, type, and radius scales. The UI had 154 scale findings. The scales must become a contract after the cleanup.

**Decision:** Lock the spacing scale 0, 2, 4, 6, 8, 12, 16, 20, 24, 32, 40, 48, 64 pixels. Lock the type scale 10, 10.5, 11, 11.5, 12, 13, 14, 16, 18, 20, 24, 30, 44 pixels. Lock the radius scale 0, 4, 6, 8, 12, 16, 999 pixels. The radius tokens are 4, 6, and 8 pixels. Negative spacing is not in the scale. A reviewed exception needs a baseline entry with a reason and an issue or an expiry.

**Consequences:** A new off-scale value fails the design gate. A scale change needs a tracker decision or an ADR, a policy diff, a baseline diff, and a gate run. The UI uses the scales at every enforced viewport.

**Amended by D-047:** D-047 replaces the whole design scale.

## D-030 — Classic rounds start at the seed

**Status:** accepted. **Decided by:** agent.

**Context:** The engine treats seed intake as a pre-round phase and calls the first exchange R1. The event length and file versions both collide with the round number.

**Decision:** Round 1 is the seed round. Rounds 2..N are exchange rounds. A full-exposure classic event with N seeded participants has N total rounds. File versions use v1..vN. The host opens R1 explicitly with the pack and a seed deadline (default 7 days). The host planner shows a host-only R1 seed band. Participant-visible schedules start at R2.

**Consequences:** The scheduler has N-1 exchange rounds. Plan and assignment rows use the display round number 2..N. Every surface derives the seed round from the round type, not from a minus-one offset. The commitment covers the R1 owner map.

**Amended by D-116:** Round 1 is a normal round; it uses the round length (no separate seed window, D-118) and no commitment covers the R1 owner map (D-117).

## D-031 — Classic round lifecycle and shared deadlines

**Status:** accepted. **Decided by:** agent.

**Context:** The engine has no round table, no shared deadline, and gives each claim its own edit window. Seed intake opens implicitly at event creation.

**Decision:** The host explicitly opens R1, then closes seed intake softly and locks the roster in one atomic action with at least two seeds. Seeds after the deadline wait for host approval. Reopen R1 is allowed before commit. Each round has one shared deadline set at open. Offers expire at that deadline and a claim uses the same deadline. Defaults are 7 days for R1, 24 hours for a normal exchange round, and 48 hours for the final exchange round. The host can move a whole round deadline for all offered, claimed, and overdue assignments, preserve individual extensions, return overdue to claimed, re-arm reminders, notify holders, and write one audit entry. Later planned rounds and the reveal shift by the same delta. Submitted work stays final.

**Consequences:** Start commits and announces the schedule. Opening R2 is a separate host action. Deadline moves do not create a new commitment. The host can reopen one submitted assignment explicitly.

## D-032 — Own assignments by default; open schedule is the only anonymity exception

**Status:** accepted. **Decided by:** agent.

**Context:** A full participant-visible matrix plus full exposure is an owner oracle: each row's missing track is that person's seed.

**Decision:** Participants see only their own assignments by default. They do not see group membership, group labels, song numbers, seed owners, titles, or comments before the reveal. The host can enable an open schedule. Open schedule means full transparency: the R2..RN matrix, seed owners, editor names, titles, and comments. The host sees a strong warning and the join card discloses the zero-anonymity exception. The R1 seed band is always host-only.

**Consequences:** Participant DTOs never carry owner IDs, group labels, or the full matrix unless open schedule is on. Stream-safe mode must redact the planner and people views, not only the reveal presenter.

**Amended by D-045:** An open schedule shows assignments only. It never shows owners, titles, or comments before the reveal.

## D-033 — Async intake, targets, windows, and expiry

**Status:** accepted. **Decided by:** agent.

**Context:** Async exposure is over-determined when the host sets songs, claims per person, and editors per track independently. The engine reuses classic rounds for async.

**Decision:** Async has its own seed intake, separate from classic R1. The host sets expected songs and claims per participant. One track per seeder, so the seeded participant count equals the track count. The host explicitly closes intake and starts the queue. Fewer seeds: the host waits or explicitly shrinks or reserves. Late seeds are off by default; the host can enable them with a feasibility check and a minimum claim quota. Claim and edit windows default to 24 hours each, are set per event, and lock at queue start. After start the host can extend a single offer, never shorten one or change the global window. Async uses handoffs, not synchronized rounds, and has no final round. First expired offer gives a 24-hour cooldown, then a re-offer. A second expiry pauses the participant until Ready or a host action. Expiry does not mark a pair seen and the pair is never re-offered. A claim marks the pair seen.

**Consequences:** The app computes editors per track from songs and claims and warns when the value is fractional. The gap report separates exposure gaps from edit gaps. Async credits use a handoff index, never a round label.

**Amended by D-041:** D-041 supersedes the expiry sentences. The re-offer option is a setting with never as the default. The first expiry starts a 24-hour cooldown. The second expiry pauses the participant. The pair is not re-offered by default.

## D-034 — max_handoffs modes and the seed budget

**Status:** accepted. **Decided by:** agent.

**Context:** The join flow collects max_handoffs, defaults to 4, and the classic scheduler ignores it. Full exposure for six people needs five exchange edits.

**Decision:** The seed is not an edit and never consumes the max_handoffs budget. The host chooses per event between strict full exposure and flexible participation. Strict mode requires every active participant to have max_handoffs at least N-1; the host must raise a low budget, bench the person as a fill-in, or switch modes before R1 closes. Flexible mode gives each participant their earliest exchange rounds up to their budget, leaves gaps for the rounds they skip, and the host fills gaps with fill-ins or manual edits. Participants do not request specific tracks; the host edits the plan manually. Date-driven availability is a separate feature and can combine with either mode.

**Consequences:** Classic no longer silently ignores max_handoffs. The planner shows coverage gaps for flexible events. Async uses the same budget for extra handoffs.

## D-037 — Formal verification program v2

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Add TLA+ trace validation of the engine, type-level anonymity, DB-enforced invariants, Apalache inductive invariants, and an untrusted-planner/verified-checker pattern with infeasibility certificates. New models stay on TLA+.

**Consequences:** specs/tla/mapping.json drives the CI formal gate. check.sh runs formal checks when Java is present and reports a skip otherwise.

## D-038 — Gherkin traceability and STE lint gates

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Every scenario maps to an executing test or carries @pending. The STE linter is a hard gate for specs/features and EVENT_SETTINGS and advisory elsewhere.

**Consequences:** The DoD becomes checkable. Unbuilt behaviour is visible as @pending.

## D-039 — Fill-in candidates exclude planned-later people

**Status:** superseded; superseded by D-049. **Decided by:** Patrik.

**Decision:** In classic mode, a person whom the locked plan assigns to a track in a later round must not take that track as a fill-in. Offer time refuses any seen pair. The seen-ledger insert fails on a duplicate.

**Consequences:** In a full N-1 classic event, regular participants cannot fill in; dedicated fill-ins are the pool.

## D-040 — Fill-in due time and flow setting

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The host sets the fill-in due time (default max(round deadline, now+24h)). The event setting fill_in_flow is host_appoints (default), auto_chain, or host_list.

**Consequences:** The next classic round waits for a fill-in. No silent auto-advance.

**Amended by D-069:** D-069 supersedes the old due-time default for auto-chain and host-list offers. Those offers have a separate claim window (default 6 hours). The edit due time starts at claim (default 24 hours). The D-040 slot default max(round deadline, now + 24h) remains for a host appointment.

## D-041 — Build the async expiry, re-offer, and claim-reminder settings

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Build expiry presets (strike+cooldown default, cooldown only, host review, none), re-offer options (never default, after cooldown, last resort, host), and the claim-reminder setting (6h, 12h, none, custom). Strikes reset on resume; auto-pause alerts the host.

**Consequences:** More settings to test. Validation refuses a reminder at or after the claim window.

## D-042 — Async release time is wall-clock in the host zone

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The async release time is HH:MM in the host IANA zone, not UTC.

**Consequences:** The release keeps its local time across DST.

## D-043 — Verifiable commitment; no replan cap

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The reveal publishes verify.txt and the bot offers /swap verify. The unenforced cap of 2 replans is dropped.

**Consequences:** Participants can verify the seal with sha256sum.

## D-044 — Build pack types, rotation modes, async late seeds

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Build pack types including none, rotation modes participants/track pools/merge-re-split (rotate-both stays rejected per D-012), and async late seeds.

**Consequences:** No-pack events become possible.

## D-045 — Open schedule shows assignments only

**Status:** accepted. **Decided by:** Patrik.

**Decision:** An open schedule shows who edits which track code in each round. It never shows owners or titles before the reveal. This supersedes the owner/title part of D-032.

**Consequences:** Invariant 3 holds in every mode with no exception.

## D-046 — Host UI direction: restrained tracker-retro Monsquaz brand

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Green #1de376 is the only action color; pink #ff007f is for the mark and the reveal only; danger is orange-red; a banded 3px green stripe; Archivo plus IBM Plex Mono; theme follows the OS; lifecycle nav; queue-first mission control; reveal stream-safe by default; engine-generated demo fixtures.

**Consequences:** Supersedes the visual parts of UX.md.

## D-047 — Design scale reform

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Type 12/13/14/16/20/24/32/44 with a locked 12px floor; spacing 0/4/8/12/16/24/32/48/64; radius 4/8/999. Supersedes D-029 and ADR 0006.

**Consequences:** Every view is migrated with no baseline exceptions for the old sizes.

## D-048 — New design-gate rules

**Status:** accepted. **Decided by:** Patrik.

**Decision:** One primary per view and per dialog, copy hygiene, a single date formatter, 24px targets, the status triple, and a pink-token restriction.

**Consequences:** Reject-list items become deterministic checks.

## D-049 — Classic fill-ins are never regular participants

**Status:** superseded; supersedes D-039; superseded by D-050. **Decided by:** Patrik.

**Decision:** In classic mode, a fill-in is only a person with the fill-in role: a volunteer or an unseeded signup converted at roster lock. A seeded participant must never take a slot as a fill-in. Offer time still refuses any seen pair, and the seen-ledger insert fails on a duplicate, as defense in depth.

**Consequences:** Fill-ins have no plan slots, so a fill-in can never conflict with a later planned assignment. Previous swaps never allowed a participant to be both. Async mode is unchanged.

## D-050 — Classic fill-in eligibility in two tiers

**Status:** accepted; supersedes D-049. **Decided by:** Patrik.

**Decision:** Tier 1: people with the fill-in role. Tier 2, used only when no tier-1 person is eligible: a seeded participant who already submitted their own track in the current round and whom the locked plan never gives that track. This happens only when the person is not guaranteed every track (groups, capped participation, or away dates). Both tiers: not the owner, never seen the track, Ready, no active track. A participant's fill-in turn is an extra turn: it does not count toward max_handoffs and it is marked as a fill-in in the credits. Offer time refuses any seen pair, and the seen-ledger insert fails on a duplicate.

**Consequences:** A person guaranteed every track can never fill in, so no plan conflict is possible. Handoff-cap counts must exclude fill-in turns, so that a fill-in turn never blocks a planned turn. Async mode is unchanged.

## D-051 — Complete opt-out with confirmation and host revert

**Status:** accepted. **Decided by:** Patrik.

**Decision:** A participant can leave at any time through /swap leave, a Leave button on every bot DM, or the host. A warning states the consequences and the person (or host) must confirm. Leave is immediate: a held track becomes a skip after claim (seen), the track returns unchanged, the fill-in flow starts, and the host gets an alert. Future plan turns become gaps. Queued offers, reminders, and nudges are cancelled, and the bot sends no further DMs; the confirmation is an ephemeral reply. The seed keeps circulating, also when the person leaves before the roster lock. Past credits keep the name. The host can revert a leave: the person confirms with a button, then gets planned turns from the next round; an auto-skipped turn stays a skip and a fill-in keeps a taken slot. Every leave and revert is audited.

**Consequences:** The planner must handle a track whose owner is not in the roster. Leavers return as fill-ins only through a host revert.

## D-052 — Classic holes instead of a blocked round

**Status:** accepted. **Decided by:** Patrik.

**Decision:** When a planned person is paused, left, or removed, the round opens for everyone else. Their cell becomes a hole: the track waits and a fill-in decision card appears (D-050 tiers, fill_in_flow). With no eligible fill-in, the track passes on unchanged. Mission control shows the holes before the host opens the round.

**Consequences:** One absent person no longer stalls the event.

## D-053 — Wrong-file repair: rewind with extra material

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The host marks a version as wrong basis. The main line rewinds to the last good version or a host-imported correct file. The current holder receives the rewound version plus the orphaned version as optional extra material. The orphaned edits are kept as a credited B-side in the album. Versions stay append-only; seen is per track, so re-delivery is safe. The plan does not change.

**Consequences:** Every person's work survives as main line, merge material, or B-side.

## D-054 — Outage recovery

**Status:** accepted. **Decided by:** Patrik.

**Decision:** On-time is judged by the Discord message timestamp with a small skew allowance. Senders get a receipt that states the send time. Offers and deadlines that passed while the bot was offline do not expire. The host sees one welcome-back card with the downtime and a recommended extension by the downtime; one click extends and affected holders get one DM.

**Consequences:** An outage never costs a participant anything. No silent change to the event clock.

## D-055 — Event pause

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Pause freezes the event clock: no offers, reminders, expiries, or nudges. The bot posts one channel message. Participants can still submit. Resume shifts every open deadline and claim window by the pause length; only people who hold a track get one DM with the new deadline.

**Consequences:** Implements the documented Paused state.

## D-056 — Change future round length after lock

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The host can change the round length for rounds not yet opened, with a date preview and one channel note. The current round uses Move round deadline. The seal covers assignments, not dates.

**Consequences:** A wrong round length is fixable without a replan.

## D-057 — Automatic backups and restore

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Before every state transition and daily: a consistent SQLite snapshot plus a blob manifest in a host-chosen folder, with retention. A restore wizard checks integrity and asks for the bot token, which is never in a backup. A single-writer guard prevents two machines from running the same event.

**Consequences:** Fixes the false RUNBOOK and REQ-OPS-001 promise.

## D-058 — Host remove and alt-account link

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Host Remove uses the D-051 leave mechanics without consent, audited. Link as same person merges seen sets and own-track exclusions; any future plan cell that now breaks an invariant becomes a hole (D-052).

**Consequences:** Bans and alt accounts no longer break invariants.

## D-059 — Co-host

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The host names a co-host Discord user. The co-host can resolve decision cards through slash commands (extend, missed, appoint fill-in). Every host action records its actor. Discord never shows the mapping.

**Consequences:** Implements the D-010 deputy.

**Amended by D-086:** D-086 supersedes the slash-command mechanism. A decision command is a button press, and the swap command has no host subcommand. The role, the permission limit, and the audit rule stay.

## D-060 — Host import version

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The host can add a version on a holder's behalf from a chosen file, with explicit overrides for size and format and an audited reason.

**Consequences:** Implements the D-015 host-import fallback.

## D-061 — Post-reveal errata not planned

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Post-reveal credit, title, and track-withdrawal edits are not planned. The reveal stays one-shot.

**Consequences:** A takedown after the reveal is handled outside the app.

## D-062 — Mirror the pinned TLA+ tools

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The formal check downloads tla2tools.jar from our own release asset, pinned by SHA-256, not from the mutable upstream asset.

**Consequences:** Upstream changes cannot break or alter the formal check.

## D-063 — At most one extra fill-in turn per person per round

**Status:** accepted. **Decided by:** Patrik.

**Decision:** A seeded participant can take at most one extra (tier-2) fill-in turn in one round. There is no event-wide cap.

**Consequences:** Rescues spread across people.

## D-064 — Auto-chain falls back to tier 2 before the host

**Status:** accepted. **Decided by:** Patrik.

**Decision:** When tier-1 people decline or time out, an auto_chain continues with eligible tier-2 participants inside the same 3-offer budget, then opens a host decision card.

**Consequences:** Fewer host interruptions.

## D-065 — Fill-in credit marks the turn

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The fill-in badge marks a turn that rescued a slot, whoever did it. Planned turns of a fill-in-role person are plain credits. Stats count rescued turns.

**Consequences:** Credits describe what happened, not who someone is.

## D-066 — Final title fallback

**Status:** accepted. **Decided by:** Patrik.

**Decision:** When the final round's cell is empty, the bot asks the person who submitted the latest version to name the track. If that person does not answer before the reveal or has left, the host names it.

**Consequences:** No track reaches the reveal without a title request.

## D-067 — Classic reveal projection recomputes on round open

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The host UI recomputes the classic reveal projection each time a round opens or a deadline moves. The host shows the result as an estimate: Reveal about Sat 19 Dec. The schedule-lock projection is not used after the event starts.

**Consequences:** A late round open does not understate the days remaining. The projection can move later during the event, and the UI must say that it is an estimate.

## D-068 — A restore invitation expires after 7 days

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The bot sends one restore invitation to a person who left. The Confirm and Decline buttons stop working 7 days after the bot sends the invitation. The host sees Restore expired and can send a new invitation.

**Consequences:** A person cannot rejoin weeks later in a different phase without a new host decision. The invitation stores its sent time.

## D-069 — A fill-in offer has a separate claim window

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Each auto-chain or host-list fill-in offer must be claimed within the claim window. The claim window default is 6 hours and it is an event setting. The edit due time, default 24 hours, starts when the person claims. This decision refines the due-time rule in D-040.

**Consequences:** A chain of 3 offers takes at most 18 hours before the host is asked. Whoever claims gets the full edit window. The engine stores the claim deadline and the edit due time separately.

## D-070 — The host-ordered fill-in list has no size limit

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The host can order any number of people in a fill-in list. The list has no fixed cap. Each offer in the list uses the claim window from D-069.

**Consequences:** A large list can delay the host decision. The UI shows the claim deadline for each offer.

## D-071 — Adopt a Rust-first verification pillar

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The project uses a Rust-first verification pillar. TLA+ and Apalache model protocols. Verus proves pure Rust functions. Kani proves bounded safety properties. Miri and Loom check undefined behaviour and concurrency. Trace validation connects the models to the engine. Mutation testing and fuzzing measure the evidence.

**Consequences:** The pillar verifies shipped Rust where possible. Dafny, Creusot, Prusti, Flux, Lean, Aeneas, Rocq, and TLAPS are not part of the pillar. A new tool needs a decision.

## D-072 — First code-tier target is the planner checker

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The first Verus target is the MSW-107 planner checker and the Hall-violator certificate verifier. The checker must accept only a valid plan. The verifier must accept only a valid Hall violator. Incompleteness is allowed: the checker can reject a valid plan with an explicit reason. The proof covers soundness and termination, not completeness.

**Consequences:** A rejected plan needs a reason. The certificate verifier is independent of the planner. The engine calls the checker before lock.

## D-073 — No interactive proofs in the verification pillar

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The pillar does not use Lean, Aeneas, Rocq, Isabelle, or TLAPS. If an automated tool cannot prove a property, the project records the gap and uses tests, TLA+, or a narrower property. A later decision can add an interactive proof for one named property.

**Consequences:** Proof effort stays bounded. Some deep properties stay unproved.

## D-074 — No fixed CI time cap for verification

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Verification jobs have no fixed time cap. Changed proofs run on every pull request. The full proof set runs nightly. If CI time delays the team, a new decision sets a cap.

**Consequences:** Proof coverage can grow. CI cost needs monitoring.

## D-075 — Every proof must earn its place

**Status:** accepted. **Decided by:** Patrik.

**Decision:** A proof stays only if it catches a bug, protects a must requirement, or proves a property that tests cannot. Every proof has a deliberately broken variant that must fail. A proof that adds no assurance is deleted in one PR.

**Consequences:** The pillar stays small and useful. Proofs are reviewed like tests.

## D-076 — Formal requirement consistency gate

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The project formalizes the normative rules in the PRD, EVENT_SETTINGS, and Gherkin into typed predicates with source links. A solver checks that all must rules are satisfiable together, that every formalized scenario is satisfiable under the rules, and that no pair of rules contradicts. An unsatisfiable core names the conflicting sources. The formalization is reviewed like a test. The gate runs when a requirement, setting, or scenario changes.

**Consequences:** A contradiction blocks the change. The formalization is a model, not the natural-language source; a stale model is a defect. A rule without a scenario or a scenario without a rule is reported.

## D-077 — No re-entry of known values in host or participant flows

**Status:** accepted. **Decided by:** Patrik.

**Decision:** A host or participant must not type an opaque ID, a track code, a round number, or a value that the app already knows or can derive. The caller must carry the context into the action. Use an inline action, a picker, a default, or an undo before a form. Every field, step, confirmation, and dialog must justify its existence. A destructive action gets one confirmation with its consequence. A reversible action does not get a confirmation.

**Consequences:** The host and participant flows get shorter. The UI must expose the context needed to choose a target. A field that cannot be justified is removed. The UI review checklist asks for the REMOVE/DERIVE/DEFAULT/CARRY/PICK/KEEP classification.

## D-078 — Simplification is a build-time and review-time gate

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Every user-facing change passes a simplification gate. The implementer classifies each new field, step, dialog, command, and confirmation as REMOVE, DERIVE, DEFAULT, CARRY, PICK, or KEEP in the PR. Every independent review includes a simplification pass. A flow that asks for a known value, an opaque ID, a track code, or a round number is a must-fix. A review that finds no simplification states that the flow is already minimal.

**Consequences:** Unnecessary burden is caught while building and in review, not after release. The PR records the justifications. The UI review waves include the simplification lens.

## D-079 — Code-derived UX contract and flow census

**Status:** accepted. **Decided by:** Patrik.

**Decision:** UX friction is enforced by a code-derived contract, not a hand-maintained UI model. Every user-facing field declares provenance (user, derived, default, carried, picked); only user and picked fields may render an input. Every command and action carries a typed target; no form asks for a track code, round number, opaque ID, or known value. Actions are a typed registry with target, precondition, label, irreversibility, confirmation or undo, and handler; string dispatch is forbidden. Copy lives in a catalog with typed variables and Discord timestamps. Action-agreement tests check that UI-enabled actions succeed and UI-disabled actions are refused or absent. Three scripted flows (setup to Round 1, fill-in assignment, reveal) have task-model step bounds and a known-bad corpus. The gate blocks a known-value field, an unhandled primary action, an enabled action the engine refuses, a raw timestamp or opaque ID in copy, a missing field provenance, or a step-bound regression. Accessibility stays in the existing Playwright, axe, and manual gate. One 5-user think-aloud is required before the first real event. No general React crawler and no hand-maintained task model.

**Consequences:** Friction defects become hard to represent, not just reviewed. The contract is code-derived and stays close to the UI. The gate is narrow enough to maintain and blocks the confirmed defect classes. Comprehension and cognitive load still need the user test.

## D-080 — Iterate UX/UI reviews until two consecutive clean rounds

**Status:** accepted. **Decided by:** Patrik.

**Decision:** After each simplification wave, run fresh critical host, participant, settings, and interaction audits. Fix every must-fix and re-capture. Stop only when two consecutive fresh rounds find no must-fix and no D-077 or D-079 violation, every should-fix is fixed or accepted with a recorded reason, and the 5-user think-aloud is complete. A round that finds the same defect class as an earlier round is a process failure, not a pass.

**Consequences:** UX work cannot be declared done after one review. The campaign continues until the stop condition is met. The review record lists every round and its findings.

## D-081 — Adopt SCSS with compiled design-gate checks

**Status:** accepted. **Decided by:** Patrik.

**Decision:** After MSW-099 merges, adopt SCSS with sass-embedded. Split App.css into @use partials; use mixins for repeated focus/control/stack patterns and @each for tone/scale variants. Tokens remain CSS custom properties. Add Stylelint with postcss-scss and strict-value rules. The design gate compiles SCSS before checking or uses a source parser with a documented @each limitation. Add docs/CSS_STANDARD.md. Do not add a second runtime token source.

**Consequences:** The build gains one dependency. The design gate needs a compile step or a second parser. Migration is 4-6 days and must follow the design branch. The line saving is modest; the structure and token enforcement are the real gains.

## D-082 — Block full Clippy pedantic on moving stable

**Status:** accepted. **Decided by:** Patrik.

**Decision:** The Rust gate runs cargo clippy --workspace --all-targets --all-features -- -D warnings with the full pedantic group. Nursery stays off. Fix all pedantic findings or add a narrow allow with a reason. Add workspace lints, clippy.toml, cargo-deny, cargo doc -D warnings, and typos. The toolchain is moving stable; a new release can add lints, and the bump PR fixes them.

**Consequences:** The first pass is large (~3,669 findings) and mostly mechanical. A new Rust release can break CI without a code change. No nursery instability. The allow list is reviewed.

## D-083 — Adopt the broad lint set with a staged pre-commit

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Adopt ESLint and Prettier, Ruff, ShellCheck, actionlint, zizmor, gitleaks, cargo-deny, lychee, markdownlint, Stylelint, knip, mypy, and CodeQL. Fix all current findings; no long-lived lint baseline. Block PRs on correctness, security, formatting, and architecture rules; run external links, full-history secrets, and CodeQL nightly. Add one parallel lint job under 90 seconds, a scripts/lint.sh entry point, docs/LINTING.md, and a pre-commit hook on staged files for the fast tools.

**Consequences:** The initial fix is ~80 findings plus action pinning. mypy has low signal until the Python tracker is typed. CodeQL adds nightly time. CI remains the authority; hooks are a convenience.

## D-084 — Fix Rust safety and integrity before the release

**Status:** accepted. **Decided by:** Patrik.

**Decision:** Before the release, fix seven Rust issues: Discord copy timestamps, the RNG failure path for event secrets and nonces, the preview URL secret, atomic settings writes, transactions for the five multi-write paths, the tick_deadlines split and error propagation, and async Tauri commands. Structural refactors (engine.rs/host.rs split, settings enums, delivery unification, clock unification) go to MSW-140.

**Consequences:** The release ships without known secret, data-loss, main-thread, or partial-write defects. The fixes touch engine/host code and must land after the current engine batches. MSW-130 covers copy timestamps.

## D-085 — Windows preview-secret permissions rely on the inherited ACL

**Status:** accepted. **Decided by:** Patrik.

**Context:** The MSW-149 review found that restrict_permissions is a no-op on non-Unix targets while the code and the PR claimed user-only access.

**Decision:** On Unix the preview secret file is created with mode 0600, and the mode is tightened on every load. On Windows the file inherits the access control list of the app-data directory, and the app sets no explicit DACL.

**Consequences:** On Windows the operating system ACL is the only protection for the preview secret. A local administrator or SYSTEM process can read the file. A later issue can add an explicit DACL if a security review requires it.

## D-086 — No slash-command options; the bot asks with buttons

**Status:** accepted. **Decided by:** owner.

**Context:** Hosts and participants cannot be expected to type parameters into slash commands. D-077 already bans asking for values the app knows. Replaces D-86, a misnumbered copy.

**Decision:** Slash commands take no options. The bot presents each choice as buttons or a select menu, one step at a time when there are several. Free text, such as a track title, uses a button that opens a Discord form with one field. A registration test fails when a subcommand has an option.

**Consequences:** join asks the track count and the timezone (for quiet hours) with buttons and select menus after the command; title opens a form; extend becomes 1/6/12 h buttons on the deadline message; host-lock and host-reveal become confirm buttons. Gherkin that names options changes through the review gate.

## D-087 — The starter file sets the track format; no file-type setting

**Status:** accepted. **Decided by:** owner.

**Context:** Event setup asked the host to tick file types. The host supplies a starter file, and every edit already keeps its format (D-015). Owner: why set file types rather than just supply the starting file.

**Decision:** Remove the allowlist from event setup. With a template starter file, its format is the event format: every seed and edit must use it, and participant copy names it. With a samples-only pack or no pack, each track keeps the format of its seed; any supported module format is accepted for a seed. A format change stays refused.

**Consequences:** Setup loses a field (REMOVE, D-077). Settings derive allowed_extensions from the pack. Join card, seed and offer DMs name the format. Gherkin on allowlists changes through the review gate. EVENT_SETTINGS rows 6 change.

## D-088 — Text rhythm and strict unstyled-class are locked design-gate rules

**Status:** accepted. **Decided by:** owner.

**Context:** Owner: texts lack spacing and look unfinished; lint so it cannot recur. Merge #80 deleted the .field stack rules; the old unstyled-class check counted ancestor-only selectors as styled.

**Decision:** design-check blocks on text-rhythm: a label, legend, heading, term or summary needs 12 px above it (or 12 px on each side of a divider) and at least twice its gap to its own help; inside a group at least 2 px; paragraph to paragraph 8 px. A must-fail cramped fixture proves the rule. unstyled-class counts a class as styled only when a combinator-free selector names it; allow-list entries need a reason in design/policy.json.

**Consequences:** Zero baseline at 1280 and 1024 after MSW-174. New defect class 'lost stack rule / cramped rhythm' in docs/UI_REVIEW.md.

## D-089 — Merge and re-split is a rotation the host can choose; rotate both stays refused

**Status:** accepted. **Decided by:** owner.

**Context:** Amends D-012 (hand-written log), which limited merge and re-split to repair. EVENT_SETTINGS and MSW-090 list it as a rotation mode. Owner, 2026-11-29: allow it as an explicit host choice.

**Decision:** Classic group rotation offers participants rotate (default), track pools rotate, and merge and re-split. With the default, plan generation never merges groups. Repair still merges when a phase is infeasible. Rotate both stays refused.

**Consequences:** ai-rules/DECISIONS.md D-012 gets an 'amended by D-089' status line; groups.feature 'Merge is a repair, not a routine phase' changes its last line to the default rotation; PRD REQ-GROUP-002 aligned.

## D-090 — A restore rebuilds seen tracks from the bot's own DMs before anything is sent

**Status:** accepted. **Decided by:** owner.

**Context:** A backup does not know about tracks sent after it was made, so a restore during an event could offer a participant a track they already had (no-repeat invariant). The bot's DMs in Discord still hold the track codes it sent.

**Decision:** After a restore of an event that is past the roster lock, delivery stays paused while the bot reads its own DM history with each participant and marks every track code it already sent as seen (and any receipt as a submission). Only then does sending resume. The host gets one summary of the recovered turns. If Discord cannot be read, sending stays paused and the host sees why and what to do.

**Consequences:** Restore preview no longer warns that repeats can happen; it says what the app will check. New restore-recovery state, scenarios, TLA (no repeat across restore), and tests.

## D-091 — A clean install runs an event; openmpt123 ships inside the installer

**Status:** accepted. **Decided by:** owner.

**Context:** live_runtime refuses to start the bot without openmpt123 and no installer bundled it; the product review found a clean install cannot run an event.

**Decision:** The installer ships a static openmpt123 per platform as a Tauri sidecar. Runtime discovery prefers the bundled binary, then PATH. If it is still missing, the host sees exactly what is lost (preview and A/B audio verification) instead of the bot refusing to start.

**Consequences:** release.yml builds the sidecar per target; app-smoke asserts preview on a clean profile; RELEASES.md sidecar section updated; binary size grows.

## D-092 — Overlap is a locked design-gate rule; the UI shows no opaque id

**Status:** accepted. **Decided by:** owner.

**Context:** Owner, 2026-11-29: in Bot identity the name and raw Discord id overflowed their track and painted over the Open invite / Refresh servers buttons. Two defects: unbreakable values without wrapping, and the app printing an opaque id (D-077).

**Decision:** design-check blocks when painted text overlaps a control on any matrix page, proven by a must-fail fixture each run. Value cells wrap or truncate (min-width: 0, overflow-wrap: anywhere) while action groups keep their size. The bot identity shows the name only; the id stays internal. Identity strings are never rendered.

**Consequences:** New defect class in docs/UI_REVIEW.md; identity_label returns the username; a long-name state is in the matrix.

## D-093 — A fixed or sticky element may not cover content; the shell reserves its own space

**Status:** accepted. **Decided by:** owner.

**Context:** Playtest wave 1: the sticky Continue bar sliced the last help line and the toast covered the Continue button. Live testing (owner) found the same class earlier.

**Decision:** design-check blocks when a position:fixed or sticky element covers a text node or control in the scrolling content at 1280, 1024 and 640, proven by a must-fail fixture. The wizard reserves the footer height; toasts occupy their own row and never cover a primary action.

**Consequences:** New locked rule fixed-overlay in scripts/design-check.mjs; defect class in docs/UI_REVIEW.md; setup-toast page in the matrix.

## D-094 — Ask for more time with one Extend button and a confirm; 1/6/12 hour buttons retire

**Status:** accepted. **Decided by:** owner.

**Context:** Smoothness research and the owner's pointer: recovery belongs on the message that creates the pressure. D-086 specified 1/6/12 hour buttons on reminders; a row of hours makes the participant choose a number they cannot judge.

**Decision:** The deadline reminder and the track card carry one Extend button. Pressing it asks 'Ask the host for more time?' with Confirm and Cancel; Confirm sends the standard first extension (6 hours) and alerts the host. The 1/6/12 hour buttons retire. /swap extend still answers with the same confirmation so a command user gets the same flow.

**Consequences:** Participant copy names one action; the extension request is the same engine path; D-086's hour-button sentence is superseded for reminders.

## D-096 — v0.3.0 does not build the future-milestone set

**Status:** accepted. **Decided by:** owner+coordinator.

**Context:** Nine scenarios describe work that EVENT_SETTINGS.md and the milestone plan put after v0.3.0: dry run, event library, co-host mapping audit, two active-replan rules, large-export choice, display-name change, bot link download, rejoin-with-replan.

**Decision:** Keep those nine scenarios in specs/features as @pending and do not build them for v0.3.0. Active replans stay excluded per EVENT_SETTINGS.md. Every other open issue is built before the release.

**Consequences:** The coverage gate reads proven or explicitly accepted as future, never a silent zero. MSW-122 and MSW-128 are deferred to v0.4; the rest have no issue.

## D-097 — Keep the domain vocabulary; define seed and claim at first use

**Status:** accepted. **Decided by:** owner.

**Context:** A second-language reviewer found claim, seed, round and Close each carrying two meanings.

**Decision:** Keep claim, seed and round as they are. Define seed and claim at their first use in participant copy (the join and pack messages) and in the help pages. Card actions say Dismiss; the roster action stays Close joining.

**Consequences:** No glossary rename, no model change. The definitions are the fix.

## D-098 — A defaulted duration keeps one primary and gains an alternatives menu

**Status:** accepted. **Decided by:** owner.

**Context:** D-094 replaced the 1/6/12-hour buttons with one Extend button to stop option walls; the owner now wants flexibility without losing the one-click default.

**Decision:** A split button: the primary label is the default (Extend 6 hours) and a chevron opens the alternatives (1, 3, 6, 12, 24 hours, custom). Same pattern wherever an action defaults a duration or a count. The default stays one press.

**Consequences:** D-094 is amended, not replaced: one primary, plus a menu. The action registry records alternatives so a new defaulted action cannot ship without them.

## D-099 — Plain words for roster, hole, stranded, wave and holder

**Status:** accepted. **Decided by:** owner.

**Context:** A bilingual reader found roster, hole/gap/empty cell, stranded, wave and holder unusual or used three ways for one thing.

**Decision:** User-facing text says: 'the people' (not roster), 'empty spot' (one word for hole/gap/empty cell), 'no one can take it' (not stranded), 'batch' (not wave, because release collides with the album reveal), 'the person editing it' (not holder). Internal identifiers, Rust types, CSS classes and the TLA models keep their names; only the copy, the glossary and the help pages change.

**Consequences:** DOMAIN.md gains an old-to-new row per term; the copy guard rejects the old words in user-facing strings; the term glossary and help pages use the new words.

## D-100 — A round's change summary is host-only; the handoff never carries it

**Status:** accepted. **Decided by:** owner.

**Context:** The owner wants to show what a person did in their round, but the product's core is that the next participant receives a track, not a report of what the previous person did.

**Decision:** The per-round change summary is shown to the host only: handover sheet, host track card, host review. It is never in the participant DM, the receipt, the handoff pack, or the offer. After the reveal, whether the album sleeve may carry it is a separate owner decision.

**Consequences:** Anonymity and the creative dynamic stay intact: the next person receives a track, not a diff. The research must mark every surface participant-visible or host-only.

## D-101 — Use participants, not the people

**Status:** accepted. **Decided by:** owner.

**Context:** D-099 replaced roster with the people; the owner prefers the product's own role word.

**Decision:** User-facing text says participants (Lock the participants, The participants are fixed, Everyone who joined). The rest of D-099 stands.

**Consequences:** D-099 is amended for that one term; the copy guard bans roster and the people as a replacement for it.

## D-102 — Per-round change summary: host-only, cached at submit, cheap signals, partial facts

**Status:** accepted. **Decided by:** owner.

**Context:** Owner wants to see what a person did in their round. Research (scratchpad/research/round-summary.md) shows openmpt123 --info gives duration, pattern/order/channel/instrument counts for every accepted format, and module_profile gives real sample names/hashes for IT/MPTM/XM/MOD; per-pattern note diffs need a parser.

**Decision:** Ship the cheap three: duration, size, sample added/removed/renamed, pattern/order/instrument counts. Measure once at submit with one --info call and store the facts (one migration). Host-only before the reveal (D-100); the post-reveal sleeve may carry them. When a format cannot be fully read, show the facts that are measurable and leave the rest out. No per-pattern note diff for v0.3.0.

**Consequences:** The handover sheet, the host track card and the host review show the summary; the sleeve gains it after the reveal; the ZIP manifest gains a field. A sidecar upgrade that changes --info keys must fall back to null, never to a wrong number.

## D-103 — A missed turn defaults to a host decision, not an automatic pause

**Status:** accepted. **Decided by:** owner.

**Context:** The veteran review found the default strike+cooldown auto-pauses a person who never received a file. D-011/D-041 describe that old default.

**Decision:** The default expiry preset opens a host decision and pauses nobody; strike+cooldown remains an explicit setting. D-011 and D-041 are superseded for the default.

**Consequences:** EVENT_SETTINGS names the one preset that pauses without a host decision; the copy says so.

## D-104 — The join DM states the three rules

**Status:** accepted. **Decided by:** owner.

**Context:** The join message never stated the deal; participants learned the rules only by breaking them.

**Decision:** The join DM states three rules in one short block: names stay secret until the reveal; you never get the track you seeded; your name appears in the credits at the end. It does not mention what the host can see.

**Consequences:** One contract paragraph in every join-shaped DM, including the host-add welcome.

## D-105 — The reveal DM may name the seed owner

**Status:** accepted. **Decided by:** owner.

**Context:** reveal.feature:167 says the reveal DM names no other participant, written before the DM existed; the channel post already credits everyone.

**Decision:** The reveal DM names the seed owner of each track it lists, like the channel post and the sleeve. The old rule is superseded and the feature text and unit test follow.

**Consequences:** No anonymity is affected: the reveal is public.

## D-106 — The reveal delivers the album: ZIP if it fits, otherwise the host's URL

**Status:** accepted. **Decided by:** owner.

**Context:** The DM promised every track in the channel but only text and verify.txt were posted.

**Decision:** At publish the bot attaches the album ZIP when it is under Discord's limit, otherwise posts the URL the host supplies; the host is warned at publish when the ZIP is too big and no URL is set. The DM states which of the two happened.

**Consequences:** The album actually reaches participants; the promise matches the delivery.

## D-107 — Skip with a confirm; a leaver is credited, told, and can ask to return; build the fun score

**Status:** accepted. **Decided by:** owner.

**Context:** Participant wave: a holder could not skip from the card, a leaver was credited in an album they never heard about and could not return, and 'season'/'fun score' appeared with no feature.

**Decision:** Add Skip to the track card behind a confirm that says the turn is burned and the track goes on. A leaver still receives the reveal DM and can ask the host to restore them from the leave receipt. Build the host-only fun/balance estimate and keep the words.

**Consequences:** MSW-284's host restore gains a participant-initiated ask; the fun score is host-only and never reaches a participant.

## D-108 — Sample and instrument names survive the handoff; a name with the sender's own name is blanked

**Status:** accepted. **Decided by:** Patrik.

**Context:** The scrub zeroed every sample name and instrument name before a file was delivered. From round 2 on, the pack's own names such as Trumpet arrived blank, which makes the edit hard. Names were scrubbed because they are free text that can carry an identity, also by accident: a tracker fills a sample name from the loaded file.

**Decision:** The scrub keeps sample names and instrument names. It still removes the song title, the song message, the tracker stamp, and the internal file names. It blanks a sample name or an instrument name that contains the sender's own Discord display name or user name as a whole word. The pack message and the join message tell a person not to write their name in the file.

**Consequences:** A leak that does not use the sender's Discord name can pass; the rule in the message covers it, and the host can read every name in the host-only change summary. Invariant 3 keeps its scope: the song title and the message never pass. The change summary can count renamed samples, because a name now survives a handoff (D-102).

## D-109 — A missed-deadline card says Decide later; Dismiss is for an alert that closes

**Status:** accepted. **Decided by:** Patrik.

**Context:** D-097 said that cards say Dismiss. On an expired-offer card Dismiss closes the alert. On a missed-deadline card the same word only folded the card into the list, and the decision stayed open: one word had two meanings.

**Decision:** The last button of a missed-deadline card says Decide later. Its consequence line says that the card folds into the list and the deadline does not change. An expired-offer card keeps Dismiss, because that button closes the alert.

**Consequences:** One word, one meaning (STE). D-097 stays in force for every card whose close action closes the alert.

## D-110 — The host can kick, ban, and block people in advance; a ban covers the linked group

**Status:** accepted. **Decided by:** Patrik.

**Context:** Kick existed as the reversible Remove on Participants (MSW-116). No ban or block list existed, so a host could not keep a person out of an event or out of future events, and could not block someone before they joined.

**Decision:** Two block lists: one for every event of the host, and one per event. A ban from the Participants row adds a block and removes the person from the event: the held turn is revoked, the seed and the edits stay in the album, and the host chooses at the ban whether the credits name the person or say Removed participant. The host can add a block in advance by picking a server member or by pasting a Discord user ID or profile link. A block covers every account linked to the person. A blocked person gets one neutral reply to a command: You cannot join this swap. Ask the host if you think this is a mistake. The bot gives no answer to their DMs and files and never stores them. The host can unblock; a restore of a blocked person needs an unblock first.

**Consequences:** A new invariant: a blocked person never holds an offer or a claim and never stores a seed in an event that the block covers. The offer guard, the join, the seed intake, the host add, the fill-in candidates, the restore, and the link check it. The public reveal surfaces read the credit choice.

## D-111 — Amend D-108: the XM tracker name stays, and the credits are named by the sheet

**Status:** accepted. **Decided by:** Patrik.

**Context:** The Gherkin review of D-108 found that the scrub keeps the XM tracker name (a player reads it to choose the playback rules, and zeroing it changed the render of every real XM file), so the decision's list must say so. It also found that 'the host app still shows the real name' is false for the reveal package, which stores Removed participant.

**Decision:** D-108 stands, with two corrections. The scrub removes the song title, the song message, and the internal file names. It keeps the sample names, the instrument names, and the XM tracker name. A hidden credit reads Removed participant in every public surface, and the Blocked people card in Settings still shows the real name.

**Consequences:** The decision text and the Gherkin match the code. Nothing else changes.

## D-112 — Cycle 5 design amendments: neutral resting status, Resume primary, one warning drawing, narrow mono, content-height cards, wider dialogs

**Status:** accepted. **Decided by:** Patrik.

**Context:** The visual and cold-start reviews of cycle 5 found rule 13 painting every resting status green, the paused screen giving its one primary to a card instead of Resume, warnings drawn five ways, monospace spread past codes and times, Settings cards stretched to equal heights, and every dialog fixed at 480 px.

**Decision:** Rule 13 (DESIGN.md) now says a resting or fixed state is neutral: text and icon, no green. Green marks an action, a choice, or a change. While the event is paused, Resume is the page's one primary. Every warning is one bordered box with a tinted background and a tone bar. Monospace is for codes, round labels, and table times only. Settings cards take their content height. A dialog may be 560 px wide.

**Consequences:** The locked design policy document is amended; the gate reads the same rules. Participants see neutral Ready rows and a neutral Connected chip.

## D-113 — Participants never see a track code; files are named Event-R3-Name

**Status:** accepted. **Decided by:** owner.

**Context:** R1 reviews: a track code is shared by the seed owner and every editor, so one public 'who has S7F3A?' can identify a seed owner.

**Decision:** No participant-facing surface shows a track code. A delivered file is named <Event>-R<round>-<recipient>.<ext> in Rounds mode and <Event>-T<turn>-<recipient>.<ext> in Queue mode. Messages name a track by the recipient's turn ('your Round 3 track', 'your turn 3'). Buttons stay bound to the exact assignment. The seed receipt says 'Your seed is in' with the stored filename. The host sees seed owner names ('Mira's seed'), not codes; the screen-share switch hides names. The code stays internal (database, logs, exports, restore recovery). The seed owner gets no progress DMs before the reveal. The reveal DM shows the full path of every track the person touched, seed included.

**Consequences:** Copy catalog, delivery captions, restore caption parser, host DTOs, People and Reveal views change.

## D-114 — The open schedule is the one setting without participant anonymity

**Status:** accepted. **Decided by:** owner.

**Context:** R1 participant review M7.

**Decision:** When the host turns on the open schedule, the event is not anonymous between participants. The host setting and the participant copy state this; no participant message promises secrecy in that mode. All other modes keep anonymity until the reveal.

## D-115 — R1 host UX: labelled phase stepper, joining term, ban credits pick, groups sentence

**Status:** accepted. **Decided by:** owner.

**Decision:** The bar under the top bar becomes a labelled stepper (Setup, Joining, Rounds or Queue, Reveal). Both modes call the first step 'joining'; 'seed' names only the first track a person sends. The block/ban dialog has no credit default; the host picks keep name or 'Removed participant'. Groups get one sentence on why they exist where they first appear.

## D-116 — Round 1 is a normal round; keep round numbers

**Status:** accepted. **Decided by:** owner.

**Context:** Agents repeatedly treated the seed round as a different kind of step and proposed renumbering rounds when the first step was called 'joining' (D-115).

**Decision:** Round 1 is a normal round whose input is the host's starter pack (or nothing). Round 2 and later take a handover from the round before. Round numbers stay: R1 is the first round. 'Joining' names the signup that happens while Round 1 is open; it does not replace Round 1 in classic mode. Queue mode has no rounds and uses 'joining' for its intake. File names use the real round number (Event-R1-Name is the Round 1 starter pack).

**Consequences:** DOMAIN.md glossary row. D-115's 'joining' applies to the signup step and the queue intake; classic copy keeps 'Round 1'.

## D-117 — Owner re-decision of core rules after the slop audit

**Status:** accepted. **Decided by:** owner.

**Context:** Four skeptical audits (domain, host, participant, process) questioned behaviour that agents built. The owner re-decided each point; earlier decisions that conflict are superseded by this one.

**Decision:** KEEP: queue mode as is; the Claim step in rounds mode; groups as is; people choose how many tracks; automatic fill-ins; restore-from-DMs (D-090); co-hosts; bans, blocks and account links; two-computer takeover; reminders as is; all track-card buttons; pause and away dates (the bot must tell the person which turns they give up); all timers (add a final-round length control in Setup); rewind and B-sides; restore-invite flow; DM-closed thread toggle; handover sheet; audit log page; restore wizard; per-type desktop notifications; host comments and stream-safe reveal as is; review URL switches; Ctrl+K palette; event-name prefix in DMs. CHANGE: penalties only lower a person's priority for future fill-ins (no cooldowns, pauses or strikes that block offers); an expired offer can come back to that person only as a last resort; late Round 1 tracks wait for host approval in both modes until the host closes Round 1 (drop the async late-seed toggle); a signup with no Round 1 track is dropped when Round 1 closes and gets one DM; extensions become one event setting: 'Always ask the host' (default) or 'Approve the first 6 hours at once'; hard auto-skip stays only as a host opt-in 'skip a missed turn after N hours grace', off by default, named as the one exception to invariant 5; round count follows the number of people (no size presets); starter pack is 'pack or no pack' (no type list, no pack-required toggle); files stay until the host deletes them (no 90-day retention for event files); 'Decide later' button removed; participants can add one optional note per submitted turn, shown at the reveal; the last editor titles the track. REMOVE: schedule commitment, verify.txt and /swap verify; participant timezone picker and quiet hours; fun score and fun stats (the old experiment's code is lost; GROUPS_SIMULATION.md stays as background).

## D-118 — Event settings: only real settings, each once

**Status:** accepted. **Decided by:** owner.

**Decision:** EVENT_SETTINGS.md lists only settings that exist, each once. Fixed behaviour (no setting): anyone in the server can join plus host add; no participant cap or waitlist; Round 1 uses the round length (drop the unenforced seed window); host picks the mode, no size rule or overcrowding warning; queue release time is set at start only; expiry is fixed (offer returns, priority drops, host told); re-offer to the same person only as a last resort; group swap cadence is 'every K rounds' only (drop Calendar and Host-triggered); group membership hidden; skip visibility is an anonymous count (delete the field); owners and titles hidden until the reveal except in the open schedule; pack rules are host review only (no sample checks); comments always optional; reveal layout fixed; large exports via a host-shared link; no replans; the host may also play. Settings added: final-round length control; extensions policy; hard auto-skip opt-in with grace hours.

## D-119 — Process cleanup after the slop audit

**Status:** accepted. **Decided by:** owner.

**Decision:** The tracker is the single decision source; ai-rules/DECISIONS.md is generated from it; duplicate and junk decision codes are cleaned so each code means one thing. Remove the tracker's PRD sign-off gate and the generated draft PRD; docs/PRD.md stays the only PRD; worktree commands no longer need --force. Keep all formal tools (TLA+, Z3, fuzzing, mutation, Kani, Miri, Loom, Verus, Apalache), STE with its lint, the two-clean-rounds review rule, and the Refract design gate; drop the per-field six-label UX paperwork and the think-aloud gate (it is owner-only and never closes for agents). Nightly and weekly CI jobs become manual (run before a release). Split engine.rs and host.rs into per-feature modules after current work lands. Use 'queue' everywhere (code, docs, UI) instead of 'async'. Every @pending scenario gets a test if the behaviour exists and is wanted, otherwise it is deleted. docs/generated/ is no longer committed; CI produces it as artifacts.

## D-120 — Pending triage follow-ups: pack review card, queue misses, link downloads

**Status:** accepted. **Decided by:** owner.

**Decision:** Keep the seed review card: the app compares Round 1 samples with the starter pack and shows the host Keep it / Ask for a new file; it never refuses a file by itself (amends D-118's 'host review only'). A missed claimed deadline in queue mode follows the auto-skip setting: with auto-skip on it returns to the queue after the grace period; with auto-skip off it opens a host decision like rounds mode, and the track waits. Build link downloads before v0.3.0: a participant can send a direct https file link instead of an attachment; the bot checks size (the event file limit) and type before storing, stores the bytes and hash, and never forwards the link. Not built for v0.3.0 and moved to the roadmap (scenarios deleted): dry run, event library, consent at join, album license line, display-name change handling, co-host mapping audit.

## D-121 — R2 review follow-ups: thread files by mention, link privacy, two open turns

**Status:** accepted. **Decided by:** owner.

**Decision:** In the private-thread fallback a participant sends a file by @mentioning the bot in the same message; the thread notice says so (no Message Content intent, no command options). Link downloads stay; the privacy note and Setup tell the host that the link's server sees the host computer's IP; links are accepted only from joined participants with an open turn or while Round 1 is open, and only when the DM text is a single link. When a person holds two or more open turns, a file is not stored until they pick the turn from buttons ('Round 2 track', 'Round 3 track'). The handover sheet and the runbook both stay, each with one sentence on when to use it.

**Amended by D-121:** The two-open-turns case cannot happen: the database allows one offered, claimed, or overdue turn per person, and a round opens only after the one before resolves. A file always goes to the one open turn; an earlier submitted turn cannot be replaced once its track has moved. No turn picker is built.

## D-122 — R3 review follow-ups

**Status:** accepted. **Decided by:** owner.

**Decision:** Rounds mode: the host button and copy say 'Close Round 1' (it also closes joining; one line says so); queue mode keeps 'Close joining'. Event setup uses one page for create and edit; locked fields show read-only. Queue mode has no expected-tracks number: the queue starts with the tracks that arrived (setup shows the live count). The host sees a track as '<owner>'s track'; 'seed' names only the Round 1 file. A text-only DM gets one hint per person per day ('I read files and buttons. Use /swap help.'). A link at a time with no open turn gets the same answer an attachment would get, and nothing is downloaded (amends D-121). In the private-thread fallback every file ask includes the @mention line, and the hint for an unmentioned message comes at most once per day. File names transliterate the recipient's name to ASCII (Åsa to Asa) and fall back to 'You' when fewer than 2 letters remain.

## D-123 — R4 review follow-ups

**Status:** accepted. **Decided by:** owner.

**Decision:** Rounds mode calls the first deadline 'Round 1 deadline' (queue keeps 'Joining deadline'). Hide names stays, off by default, only for screen sharing; it masks who made what (seed owners and the schedule matrix), and the host otherwise always sees every name. The host gets an A/B player per submitted turn: play the version before and after at the same position, with the change summary, from People, the round view, and the reveal preview. The runbook sits next to the handover sheet on Mission control, each with its one-line purpose. The track card's Step in button is a real opt-in: pressing it marks the person as willing to take extra tracks (they rank higher for fill-ins); pressing again undoes it. In the private-thread fallback a message that mentions the bot and holds only a link is read like a DM link. A late file that arrives before the round moves on counts; its receipt says so and the host sees it marked late.

## D-124 — R5 review follow-ups

**Status:** accepted. **Decided by:** owner.

**Decision:** Away dates added after a plan exists keep the edit; the copy says which planned rounds already hold the person's turn and that the host can move it. Only the final editor is asked to name a track before the reveal; the host can name an untitled track in the reveal preview. /swap join from a seeded participant answers with the real phase state (Round 1 open, Round 2 arrived, the queue is running, paused) and points to /swap status. A restore sends one mode-aware welcome. In queue mode Publish is blocked until the queue is done (every track finished or the host stopped the queue), and the page names the tracks still out. The handover sheet uses Step N rows with the person and the late mark in queue mode. Reopen Round 1 with a draft plan asks for confirmation and voids the plan, like the add-person dialog. Hide names keeps its narrow rule (who made what) and must cover every place a seed owner or an editor name appears in host screens. The phase stepper wraps or scrolls instead of clipping at 640 px and 200% zoom.

## D-125 — R6 review follow-ups

**Status:** accepted. **Decided by:** owner.

**Decision:** Queue mode: when the queue is stopped or finishes, each track's final editor is asked to name it, with a short title deadline before Publish. The open schedule works in queue mode too: participants can see a live 'who edited what so far' history (no plan is needed). The starter pack is posted in the announcement channel so anyone can download it, and a person who joins by file without /swap join still gets it once. After Round 1 closes, the pack review ask is disabled with the reason. A final editor can rename the track until the reveal, and the change is audited. 'Stop the queue' sits on Mission control and on the blocked reveal card, with one confirmation. After the lock, away dates are not offered; the pointer goes to Pause new offers. Missing titles stay advisory: the reveal shows '<owner>'s track'. A pause freezes offers, releases, reminders, and manual fill-in appointment. Blocking defaults to this event, with an option to block in every event.

## D-126 — R7 review follow-ups

**Status:** accepted. **Decided by:** owner.

**Decision:** While an event is paused every time judgement uses the pause start: claim, seed, submit, late marks and reminders behave as if the clock stopped, and deadlines resume with the pause shift. The host can stop the queue while paused. After a queue stop, final editors get 24 hours; Mission control keeps a line naming that time, after which the host may publish and can still name remaining tracks in the preview. Deleting event data requires typing the event name. After the lock, away dates are refused by the engine too (D-125). Round 9 and later reviews focus only on high-risk areas and the latest diff (owner direction), not the whole product again.

## D-127 — R8 focused review must-fixes and v0.3.1

**Status:** accepted. **Decided by:** owner.

**Context:** Ten focused reviews after D-126 found remaining must-fix wrong states. The stale v0.3.0 tag points 44 commits behind and its release runs failed.

**Decision:** Fix every must-fix from the ten focused reviews before release. Release v0.3.1 from HEAD instead of moving the stale v0.3.0 tag. After these fixes, one must-fix-only review round runs; release when it returns zero must-fix (owner's convergence rule). Should-fix items are fixed when cheap or recorded as accepted. Pause freezes fill-in offers, queued offers and reminders. A block beats a pending restore. A removed person gets a host restore route.

## D-128 — The reveal closes every open round

**Status:** accepted. **Decided by:** agent.

**Context:** A live test published the reveal while Round 1 stayed open. The event card kept a deadline, and Delete event data refused with an open round.

**Decision:** Publishing the reveal closes every open round in the same transaction. The event then shows no round deadline, and the host can delete the event data.

**Consequences:** Reveal is the end of the round schedule. A later delete no longer needs a manual round close.

## D-129 — A removed participant's comment reads "a removed participant"

**Status:** accepted. **Decided by:** agent.

**Context:** A live reveal showed a removed person's comment with the label Removed participant and the hidden name was not shown. The label read like a name.

**Decision:** A comment from a removed or hidden person keeps its text and shows the author as a removed participant. The host comment still reads Host. Public credits keep Removed participant.

**Consequences:** The reveal shows the comment without suggesting that the label is a person's name.

## D-130 — A seed join after the first step opens gets the starter pack in the DM

**Status:** accepted. **Decided by:** agent.

**Context:** A person who joined by sending a seed could see the starter pack only in the announcement channel. The DM had no download button.

**Decision:** When a person joins with a seed after Round 1 or joining opened and the event has a starter pack, the bot sends the pack in the DM. The pack keeps one delivery per person, so an earlier pack is not sent twice.

**Consequences:** Every participant can download the pack from their own chat.

**Amended by D-136:** The pack DM covers the join and file-join paths. A late seed uses the public pack post (D-136).

## D-131 — Join DMs leave out the second-account rule

**Status:** accepted. **Decided by:** agent.

**Context:** The join, welcome, and receipt DMs named the second-account rule. The host wants the idea out of the first messages.

**Decision:** The join-shaped DMs do not mention a second account. /swap help and the host account-link screens keep the rule.

**Consequences:** A person learns the rule only when they ask for help or the host links an account.

## D-132 — Offer controls say Pause offers and Resume offers

**Status:** accepted. **Decided by:** agent.

**Context:** The track card said Pause new offers and Resume. The host and participants asked what each control does. Step in had no explanation.

**Decision:** The card and the help say Pause offers and Resume offers. One line says that pause stops new offers and keeps the current track. The card and help also explain that Step in asks the person first for an extra editor.

**Consequences:** The two controls that change offers use the same noun and the same opposite.

## D-133 — The app starts at login by default

**Status:** accepted. **Decided by:** agent.

**Context:** After a computer restart the app did not run, so the bot was offline and its status message was four days old. The host expects the bot to come back.

**Decision:** A new install starts the app when the host signs in. The host can turn Start when I sign in off in Settings. An older settings file also reads as on.

**Consequences:** The bot is normally ready after a restart. A host who does not want the cost turns the setting off.

## D-134 — Warn when the reveal channel overlaps another channel

**Status:** accepted. **Decided by:** agent.

**Context:** A live event posted its reveal in the general channel. The album was buried among other messages. The host asked for a dedicated event channel.

**Decision:** The bot setup warns when the reveal channel is the announcement channel or the host channel. The reveal page repeats the warning before publish. The app does not refuse the publish.

**Consequences:** The host keeps the choice and sees the cost before the album goes out.

## D-135 — The invite names Manage Messages and the pin failure names the fix

**Status:** accepted. **Decided by:** agent.

**Context:** The bot could not pin the status post in a live test. The host did not know which permission the bot needed.

**Decision:** The bot invite asks for Manage Messages. The bot setup names why the bot needs it. A failed pin writes a host alert that names the permission and the channel.

**Consequences:** The host can repair the permission from the message that reports the failure.

## D-136 — A late seed gets the pack from the announcement channel

**Status:** accepted. **Decided by:** agent.

**Context:** D-130 covers a person who joins with a seed during the first step. A late seed accepted after the deadline follows a different path, and no pack DM is sent there.

**Decision:** The late seed receipt names the cap. The starter pack stays in the announcement channel, where every participant can download it. The app does not send a second pack DM for a late seed.

**Consequences:** D-130's pack DM covers the join and file-join paths. The public pack post covers a late seed.

## D-137 — Album art is optional and travels with the event

**Status:** accepted. **Decided by:** agent.

**Context:** The live host asked for a way to upload album art. The current ZIP has a generated SVG cover only.

**Decision:** The host can upload one PNG or JPEG up to 8 MB before the reveal. The reveal posts it as its own image before the album. The ZIP keeps the art file and the generated cover.svg. The app refuses the upload after the reveal.

**Consequences:** The host sets the visual identity without changing the generated credits cover. No image crosses IPC.

## D-138 — Repair bot access makes the bot leave and rejoin

**Status:** accepted. **Decided by:** agent.

**Context:** A live host fixed a lost bot permission by kicking the bot and adding it again. The app only said to check the connection.

**Decision:** A saved connection offers Repair access. The app confirms once, makes the bot leave the server, and opens the invite link. The bot key and channel choices stay. The host adds the bot again and chooses Reconnect bot.

**Consequences:** The host can repair a stale permission grant from the setup dialog. No host action is silent or automatic.

## D-139 — The starter pack has its own card before Round 1

**Status:** accepted. **Decided by:** agent.

**Context:** The host saw the pack upload inside the Round 1 card and thought Round 1 had to be configured first.

**Decision:** The starter pack appears in its own card above the Round 1 card in the setup and joining phases. The upload stays optional and locks when Round 1 opens.

**Consequences:** The pack order is visible before the round controls. The engine gate is unchanged.

## D-140 — Long new-name lists unfold after six names

**Status:** accepted. **Decided by:** agent.

**Context:** A live host said a comma-separated new-name list was messy and suggested a table or Read more.

**Decision:** The reveal versions card lists one new name per line. A list longer than eight names keeps the first six and offers Show all with the full count. Compare before/after uses the same list.

**Consequences:** A long tracker name list no longer reads as a wall. The full list stays one click away.

## D-141 — A hidden owner's untitled track is not named after them

**Status:** accepted. **Decided by:** agent.

**Context:** A hidden credit reads Removed participant. An untitled track then read Removed participant's track, which sounded like a person's name.

**Decision:** When the seed owner's public credit is hidden, the public reveal and the host album label an untitled track Untitled track with its position. A normal owner keeps the possessive label.

**Consequences:** The D-129 anonymity wording is consistent. The position keeps two untitled tracks apart.

## D-142 — Show warnings scrolls the content pane

**Status:** accepted. **Decided by:** agent.

**Context:** In the live app, Show warnings moved the whole shell up by 537 pixels because the hash jump scrolled the root.

**Decision:** The warnings link prevents the hash jump, focuses the warnings heading without scrolling, and scrolls only the content pane.

**Consequences:** The sidebar and top bar stay fixed. Keyboard focus still moves to the warnings heading.

## D-143 — Deadline fields offer hour chips

**Status:** accepted. **Decided by:** agent.

**Context:** Every deadline change is typed as a date-time string. A host usually nudges a deadline by hours, not by days, because a round is about one day.

**Decision:** A deadline field can show +1 h, +6 h, and +12 h chips beside the text field. A chip adds its hours to the parsed value and writes the one text format. The seed deadline, the round deadline, and the seed extension offer the chips.

**Consequences:** The host adjusts a deadline with one click and can still type any value. No day or week chip is offered because it would double a one-day round.

## D-144 — The lock toast carries the next step

**Status:** accepted. **Decided by:** agent.

**Context:** After Lock schedule the host stayed on the planner while Open Round 2 lived only on Mission control.

**Decision:** The lock confirmation keeps its two decisions, and its success toast carries a Go to Mission control action.

**Consequences:** The host reaches the next step in one click without merging two decisions.

## D-145 — Status carries the current limit and the stage

**Status:** accepted. **Decided by:** agent.

**Context:** A person pressing Change limit saw only the allowed range, and /swap status before the first step opened read like a running event.

**Decision:** The status first line says how many tracks the person can edit now. The limit picker repeats the current number. Before the first step opens, status says Round 1 has not started (or joining has not opened) with the same words as the join answer. Help names /swap status, /swap pause, /swap resume, and /swap leave.

**Consequences:** A known value is shown where it changes, and a draft event never reads as running.

## D-146 — Participant copy tells the truth about who can see what

**Status:** accepted. **Decided by:** agent.

**Context:** A participant review found 'Nobody sees who made what until the reveal', which is false because the host sees the mapping, and a DM hint that pointed to a guild-only command.

**Decision:** The about line says other participants do not see who made what until the reveal. The join rules say the name stays secret from other participants. The DM text hint names sending a file or a card button, never /swap help. The offer explanation ends at the track going to someone else. A skip answers the interaction once and leaves the detail to the DM receipt.

**Consequences:** No participant copy implies perfect anonymity or points to a command that cannot run in the chat.

## D-147 — The reveal closes with a thank-you

**Status:** accepted. **Decided by:** agent.

**Context:** The reveal post and DM reported the album but said nothing to the people who made it.

**Decision:** The reveal channel post and the reveal DM end with 'Thank you for making something none of us could have made alone.'

**Consequences:** The reveal reads as a closing moment, not only a report.

## D-148 — The join and pack copy names the tracker and the link tip once

**Status:** accepted. **Decided by:** agent.

**Context:** A join with a starter pack read OpenMPT three times and repeated the 'send a link' tip in two messages.

**Decision:** The tracker line is 'Use a tracker such as OpenMPT (free, openmpt.org).' The join DM leaves out the link tip when the starter pack message carries it.

**Consequences:** Each message names the tool and the tip once. A join without a pack keeps both.

## D-149 — The setup files block states facts only

**Status:** accepted. **Decided by:** agent.

**Context:** The Setup advanced block had a 'Starter pack and files' heading and a paragraph that sent the host to Mission control, where the pack upload lives.

**Decision:** The block has no heading and no pack-upload pointer. It keeps the default formats, the scrub fact, the size limit, and the link-download privacy note.

**Consequences:** Setup never looks like the place to upload a pack, and the privacy note keeps its one home.

## D-150 — The pause confirmation matches its control

**Status:** accepted. **Decided by:** agent.

**Context:** The card said Pause offers while the confirmation button said Pause. A pause is reversible but gives up planned turns.

**Decision:** The confirmation keeps the danger style and its button says Pause offers.

**Consequences:** The label matches the control the person pressed, and the style still states the cost.
