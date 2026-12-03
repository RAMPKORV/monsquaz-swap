# Rust standard

This standard applies to every Rust file under `crates/` and `src-tauri/`. It
encodes D-082, D-084, and the Rust parts of D-071 and D-076. `docs/CODE_STANDARDS.md`
owns the precedence. The lint configuration and the pedantic cleanup land in
MSW-145. This document is the contract that the configuration must implement.

The standard is normative now. A new violation is a review finding even before
the tool config lands.

## Workspace shape

The dependency direction is fixed. An arrow means "may depend on".

```text
swap-core  <--  swap-db  <--  swap-engine  <--  src-tauri
                                  ^
                    swap-files ---+
                    swap-discord -+

swap-sim, swap-privacy, swap-e2e, swap-acceptance, swap-plan-check
are support crates. They follow the same rules.
```

| Crate | Role | Must not depend on |
|---|---|---|
| `swap-core` | domain types, invariants, planner, state machines | `swap-db`, `swap-files`, `swap-discord`, `swap-engine`, `src-tauri`, Tokio, rusqlite, chrono, Tauri |
| `swap-db` | schema, migrations, repositories, codecs | `swap-engine`, `swap-discord`, `src-tauri` |
| `swap-files` | intake, hash, scrub, store, render | `swap-engine`, `swap-discord`, `src-tauri` |
| `swap-discord` | Twilight adapter, transport contract, router | `swap-engine`, `swap-db`, `src-tauri` |
| `swap-engine` | event commands, plans, effects, and the async inbound/delivery edge | `src-tauri` |
| `src-tauri` | window, tray, keychain, IPC, supervisor | nothing below it |
| `swap-sim` | deterministic simulation | `src-tauri` |
| `swap-privacy` | export, delete, retention | `src-tauri` |
| `swap-e2e` | end-to-end harness and bridge | `src-tauri` outside the `bridge` feature |

Rules:

- `swap-core` must stay pure. It must not read a file, open a socket, start a
  runtime, read a clock, or name a Discord or Tauri type.
- The `swap-engine` command and state layer must stay synchronous. It commits
  state and returns `Effect` values. It must not call Discord or Tauri.
- The `swap-engine` async edge (`inbound.rs` and `delivery.rs`) is the
  transport adapter. It uses the `DiscordPort` trait from `swap-discord` and
  runs the effects. It must not contain a domain rule.
- `swap-discord` must map payloads. It must not contain a domain rule.
- `src-tauri` must stay thin. It validates DTOs, calls the engine, and maps the
  result to IPC. It must not contain a second copy of a domain rule.
- A new crate needs an issue and a row in this table.
- A dependency that points against an arrow is a review finding. Move the type
  or invert the port.

## Visibility and API surface

- A private item is the default. Use `pub(crate)` before `pub`.
- Use `pub` only for a caller in another crate. A public item is a contract.
- Re-export a curated list at the crate root. Do not write
  `pub use module::*`.
- A type with an invariant keeps its fields private. It exposes a checked
  constructor and getters. A plain record or DTO can expose fields.
- Do not use a bare `String` for a domain identity in a public signature. Use
  `ParticipantId` or `TrackCode`. `EventRecord.id: String` is current debt; do
  not copy the pattern.
- Add `#[non_exhaustive]` to a public error enum that can grow. The caller then
  keeps a wildcard arm.
- A database row type and an IPC DTO are different types when their shapes
  differ. Do not serialize a database row directly to the UI.
- A public function with more than one failure mode returns a typed error. It
  does not return `Option<T>` for an error.

## Errors

Each layer owns one error enum at its public boundary. A pure submodule can
keep a focused enum, for example `ScheduleError` or `LedgerError`, and the layer
re-exports or wraps it. Do not add a second general-purpose error for the same
layer.

| Layer | Enum |
|---|---|
| domain | `LedgerError`, `ScheduleError`, `StateError`, `GroupScheduleError` |
| database | `DbError` |
| files | `FileError`, `StoreError`, `ScrubError`, `PrepareError` |
| Discord | `DiscordError`, `GatewayError`, `SetupError`, `AttachmentError` |
| engine | `EngineError`, `DeliveryError`, `SettingsError` |
| privacy | `PrivacyError` |
| IPC | one structured `IpcError` |

Rules:

- Use `thiserror::Error`. Do not add `anyhow` to a library crate. A binary can
  use `anyhow` at `main` only. The workspace has zero `anyhow` uses today.
- A variant carries the values that a caller needs to act. Do not flatten a
  typed value into a `String` payload.
- `#[from]` is for a direct lower-layer error. `#[error(transparent)]` is
  allowed only when the lower message is already actionable. Add context when
  the caller needs the failed action.
- When an error crosses a layer boundary, `map_err` must keep the source
  error. A `map_err(|_| ...)` that drops a foreign error at a boundary is a
  defect. A local mapping can discard a detail that the caller must not see,
  such as an HTTP status body, and must state why.
- A layer maps an error once, at its boundary. It does not log and return the
  same error twice. Log at the edge, in `src-tauri` or the supervisor.
- An IPC command must not return `Result<T, String>`. The exact type is future
  work; the shape is fixed:
  ```rust
  #[derive(Debug, Serialize)]
  #[serde(rename_all = "camelCase")]
  pub struct IpcError {
      pub code: IpcErrorCode,
      pub message: String,
      pub detail: Option<String>,
      pub retryable: bool,
  }
  ```
  `IpcErrorCode` is a serde enum with stable variants. The UI switches on
  `code`. The UI must not parse `message` to decide what happened.
- `message` is participant-safe or host-safe copy in ASD-STE100. Do not put a
  token, an absolute path, a Discord payload, or a SQL statement in it.
- The survey found 92 `Result<_, String>` sites in `src-tauri`. They are debt.
  New IPC commands use a typed error.
- A failed random source returns an error. Never derive a secret from time, a
  counter, a process id, or an address. `random_hex_128` has a time fallback
  today; MSW-149 removes it. The preview secret has the same rule.

## Panics and integer safety

Production code must not panic. Tests may use `unwrap`, `expect`, `panic!`, and
indexing.

| Forbidden in production | Use |
|---|---|
| `unwrap()` | `?`, `ok_or`, `ok_or_else` |
| `expect("...")` | a typed error |
| `panic!`, `todo!`, `unimplemented!` | a typed error |
| `unreachable!` | an exhaustive `match` or a typed error |
| `x[i]` | `x.get(i).ok_or(...)` |
| `&x[a..b]` | `x.get(a..b).ok_or(...)` |
| `a / b` with a variable `b` | `checked_div` |
| `a as u32` | `u32::try_from(a)` |
| `len() as i64` | `i64::try_from(value.len())` |

Rules:

- A widening `as` cast is allowed: `u32 -> u64`, `u64 -> u128`, `i32 -> i64`.
  A narrowing or sign-changing cast uses `try_from`.
- `debug_assert!` is for an internal invariant. It must not have a side effect.
- A poisoned mutex can recover with `PoisonError::into_inner` only when the
  protected value is still valid. `DeliveryWorker::db_guard` does this. State
  why in a comment.
- `catch_unwind` belongs at one supervisor boundary. It is not control flow.
- A panic in the bot task must not kill the host. The gateway task is spawned
  and its `JoinHandle` is observed. The current supervisor reconnects after a
  transient transport error and stops on a fatal error; it does not restart a
  panicked task. The release profile keeps `panic = "unwind"` for this reason.
  An automatic restart is a target, not current behaviour.
- The 2026-11-28 survey at `01d04c8` counted 533 lines that contain
  `.unwrap()` or `.expect(` outside the `tests/` directories in `crates/` and
  `src-tauri/`. MSW-145 enables the restriction lints and fixes them.

## Time, UTC, and zones

- The database stores a UTC instant as `INTEGER` epoch seconds.
- Every time name carries its unit:
  - `now` is the one exception. It is UTC epoch seconds at the call site.
  - An instant ends in `_at`, for example `due_at`.
  - A duration ends in `_secs`, `_millis`, `_hours`, or `_days`.
  - A count ends in `_count`.
  - A size ends in `_bytes`.
- The target types are `Timestamp` for an instant and `Seconds` for a duration.
  Add them with the deferred structural work. Until then, a bare `i64` is
  allowed only when the name and the doc comment state the unit.
- Parse an IANA zone with `chrono_tz::Tz` at ingress. Store the canonical zone
  name. Reject an unknown zone with a typed error. Do not store an offset and
  call it a zone. Current debt: `host.rs::validate_settings` checks only a
  non-empty string of at most 64 characters, and `format_local_time` falls back
  to UTC. MSW-139 adds the typed IANA validation.
- Do not use `chrono::Local`, a fixed offset, or the OS zone for event logic.
  The host zone is display input. Event time is UTC.
- Test the spring-forward and fall-back boundaries. A duration is not a local
  wall-clock difference.
- One `Clock` trait is the only source of time. `SystemClock::now` is the only
  production call to `SystemTime::now`. Tests use `FixedClock`.
- `swap-discord::gateway::Clock` is a second clock today. The deferred clock
  work unifies it with `swap_engine::clock::Clock`.
- `src-tauri::host::now_secs`, `now_nanos`, `preview::secret`, and
  `swap-engine::ids::random_hex_128` read the system clock directly. They are
  debt. New code injects the clock.
- `tokio::time::sleep` is not allowed in domain or engine logic. Sleep through
  the clock port so a test can advance time.
- Discord copy uses `<t:...>` timestamps. It must not print a raw epoch.
  Current debt: `engine.rs:733`, `766`, `3586`, and `3668`, and
  `inbound.rs:548` still print epoch seconds. MSW-130 and D-084 fix them, and
  MSW-130 covers the remaining sites. Do not copy the pattern.

## Database and transactions

- One long-lived `Db` handle per process. The Tauri app owns it. The bot and the
  delivery worker borrow it through the managed handle.
- `src-tauri/src/host.rs` calls `open_db` in 41 places today. That is debt. A
  command must not open a new connection.
- All writes go through one writer. The bot must never open a second writer.
  Run synchronous `rusqlite` work on `spawn_blocking`.
- A command with two or more writes uses one transaction. Use
  `TransactionBehavior::Immediate` through `engine::begin` and `engine::commit`
  or a repository helper. This is SQLite `BEGIN IMMEDIATE`. Do not nest
  transactions. Do not commit halfway.
- A read-only query can use `db.conn()`.
- `Db::open` sets WAL, `foreign_keys=ON`, `synchronous=NORMAL`, `busy_timeout`,
  and `temp_store=MEMORY`. Do not duplicate these pragmas in a repository.
- Migrations run at startup through `migrations::migrate`. The schema version
  lives in `user_version`. Never edit an applied migration. Add a new one.
- A migration has a test from the previous schema. `SchemaTooNew` must fail
  closed when the file comes from a newer app.
- Every enum stored as `TEXT` has a `CHECK (column IN (...))` in the schema and
  a `from_db` decoder in `swap-db/src/codec.rs`. A new variant updates the Rust
  enum, the CHECK, and the decoder in one change. `InvalidEnum` is the guard.
- `settings_json` is a boundary blob. Creation validates the settings before the
  insert (`engine.rs:521` and `532`; `host.rs:1630`). The gaps are read
  validation (`engine.rs:6155` and `inbound.rs:921`) and the plan blob write
  (`engine.rs:1791`). The blob has no version field. Do not add a new untyped
  JSON column. The deferred settings-enum row adds typed enums and a validated
  local time; it does not add a version field.
- Name every column in a query. `SELECT *` is forbidden; the code has zero
  today. Map a row to a private `Raw*` struct at the boundary.
- Use parameters for every value. Table and column names are constants.
- Store a Discord snowflake as `TEXT`. JavaScript loses precision above
  `2^53`. If a column is `INTEGER`, convert through `u64`, never through `i64`
  with a sign assumption.
- Store a new boolean as `INTEGER NOT NULL CHECK (column IN (0, 1))`. The
  existing boolean columns (`audio_verified`, `final`, `reminded_50`,
  `reminded_80`, `reminded_95`, `deadline_reminded`) lack the CHECK. Add it
  when a migration changes the table. Do not add a boolean without the CHECK.
- Use `NULL` for "unknown". Do not use `0` or `-1` as a sentinel.
- A database constraint is a domain guard. Map a violation to a typed error,
  as `DbError::SeenPairRepeat` does. Do not swallow it.
- Write a settings file atomically. Write a temp file in the same directory,
  call `sync_all`, then rename it over the live file. `host::write_settings`
  uses `fs::write` today; MSW-147 fixes it. A backup is not a transaction.
- A Tauri command that reads the database, a file, or the keychain is `async`.
  It moves the blocking work to `spawn_blocking`. A sync command validates
  DTOs only. A sync command must not block the UI thread.

## Naming and units

- Use the glossary in `ai-rules/DOMAIN.md`. Write `participant`, `host`,
  `event`, `track`, `seed`, `offer`, `claim`, `submit`, `skip`, `reveal`.
- Do not use `user`, `song`, `game`, or `admin` in an identifier. Use
  `participant_id` for a participant. Use `discord_user_id` only for the raw
  Discord identity. The schema column `user_id` is current debt; do not add a
  new `user` name.
- Types use `CamelCase`. Functions, modules, and fields use `snake_case`.
  Constants use `SCREAMING_SNAKE_CASE`.
- A boolean starts with `is_`, `has_`, or `can_`. Do not use `flag`.
- A trait names a capability: `Clock`, `DiscordPort`, `Renderer`. Do not add an
  `I` prefix.
- A test name states the behaviour. Do not add a `test_` prefix.
- A file name matches its main module or type.
- A public error variant is a noun phrase, for example `EventNotFound`.

## Function shape

| Limit | Value | Action when exceeded |
|---|---|---|
| parameters | 6 | pass a request struct |
| body length | 200 lines | split by use case |
| cognitive complexity | 25 | extract a named step |
| nesting | 3 levels | use a guard clause or `let else` |
| boolean mode parameters | 0 | use an enum |

Rules:

- A boolean parameter that selects a mode is forbidden. It hides the call site.
  Use `enum DeadlineAction { Extend, Miss, Reassign }`.
- A stringly action is forbidden. `decide_deadline(action: &str)` at
  `crates/swap-engine/src/engine.rs:5053` matches `"extend"` and `"missed"`.
  Replace it with an enum.
- One function does one job. A function that reads, validates, writes, and
  formats is four functions.
- Prefer an exhaustive `match`. Do not use a catch-all arm to hide a new
  variant.
- `tick_deadlines` in `crates/swap-engine/src/engine.rs` is 20 lines and one
  `tick_event` call per active event; PR #100 split it. The code-health survey
  reports 205 for an older tree, so the figure in that scan is stale.
  `DeliveryWorker::drain` in `crates/swap-engine/src/delivery.rs` is 28 lines
  and calls `decode_row`, `send_row`, and `record_row`. `scripts/complexity.mjs`
  reports cyclomatic complexity for any function: `drain` is 5, `send_row` 15,
  and `record_row` 20.
- Use `scripts/complexity.mjs` to measure a function before and after an
  extraction. It is one consistent heuristic, not Clippy's cognitive metric.
- Do not add another match arm to a function that is already over the limit.
  Extract the new behaviour first.
- `crates/swap-engine/src/engine/` and `src-tauri/src/host/` hold one module
  per feature (D-119). Keep each module below about 2,500 lines. Put a new
  feature in a new module and re-export it from `engine.rs` or `host.rs`.

## Testing

| Layer | Location | Proves |
|---|---|---|
| unit | `#[cfg(test)]` in the module | one rule or one error path |
| integration | `crates/*/tests/` | repository, file, adapter, engine flow |
| property | `proptest` | no-repeat, no-own-track, completeness, determinism |
| acceptance | `crates/swap-acceptance` | a Gherkin journey |
| simulation | `swap-sim` | long events, churn, adversarial input |
| E2E | `swap-e2e` | engine through a local Discord simulator |
| UI | `ui/src/*.test.tsx` | view, state, accessibility basics |

Rules:

- A bug fix adds a regression test that fails on the old code.
- A test that depends on time, randomness, or storage uses a fixed clock, a
  fixed seed, a temp directory, and an in-memory database. It must not depend on
  the wall clock or the developer machine.
- Do not use `sleep` to wait for a state change. Advance `FixedClock` and call
  the command.
- A fixture is generated and tiny. Put a sentinel string in each metadata field.
  Never commit a personal or copyrighted file.
- A copy snapshot is exact. Update it in the same change as the copy. Do not
  use a wildcard to hide a copy regression.
- Fault injection is explicit. A fake `DiscordPort` returns 429, 500, a timeout,
  or a permanent error. `wiremock` covers HTTP shapes. A corrupt delivery
  payload and a restart are mandatory cases.
- A test may use `unwrap`, `expect`, `panic!`, and indexing. Production code
  may not.
- A test that proves a Gherkin scenario carries `// scenario: <name>`. The
  scenario has no `@pending` tag. `node scripts/trace-scenarios.mjs --check`
  must pass.
- Do not add a retry to hide a flaky test. Add the seed, the issue, and the
  quarantine label.
- `cargo test --workspace` is the minimum. Run the manual mutation job
  (`gh workflow run mutants.yml`) for a change to `swap-core` or the scheduler.

## Unsafe

- A crate with no unsafe code uses `#![forbid(unsafe_code)]`. No crate has the
  attribute today. MSW-145 adds it.
- A crate with a reviewed exception uses `#![deny(unsafe_code)]` and one
  `#[allow(unsafe_code)]` on the smallest item. No crate has the deny attribute
  today.
- Every unsafe block has a `// SAFETY:` comment. The comment states the
  invariant, why the call meets it, and what would break it.
- The only current unsafe block is `crates/swap-e2e/src/bridge.rs:57`. It sets
  process environment variables in edition 2024. It is test-only. It has a
  plain comment today, with no `// SAFETY:` comment, no narrow allow, and no
  crate deny attribute. MSW-145 adds them.
- Do not use unsafe for performance without a benchmark, a decision, and a
  fallback plan.
- An FFI boundary needs its own module, a safe wrapper, and tests for the
  failure path.

## Documentation

- Every library crate must have a `//!` crate comment. It states the purpose,
  the invariants, and the layer boundary.
- The target is `#![deny(missing_docs)]` on `swap-core`, `swap-db`,
  `swap-files`, `swap-discord`, `swap-engine`, `swap-privacy`, and
  `swap-plan-check`. No crate enables it today. MSW-145 adds the attributes and
  fixes the missing docs.
- Every public item has a `///` comment. The comment states the contract, not
  the implementation.
- Every public function that returns `Result` has an `# Errors` section. List
  the conditions that a caller must handle.
- Every public function that can panic has a `# Panics` section. Under this
  standard most functions must not panic, so the section is rare.
- Every unsafe function has a `# Safety` section.
- A parser, codec, or constructor has a doc example when the shape is not
  obvious. Use `no_run` when the example needs I/O.
- A comment explains why. The code explains what. Do not keep a commented-out
  block.
- `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features`
  must pass. This checks rustdoc warnings. It does not enable `missing_docs`;
  the crate attribute does.

## Allows and lint expectations

- Prefer `#[expect(lint, reason = "MSW-###: ...")]`. It fails when the lint
  stops firing, so a stale suppression is visible.
- Use `#[allow]` only when `expect` cannot apply, for example inside a macro.
- A suppression names the reason and the issue. A reason without an issue is
  not reviewable.
- Scope the suppression to the smallest item. A module-level or crate-level
  `allow` needs a decision.
- Do not use `#[allow(dead_code)]` to keep unused code. Delete it, or link the
  issue that will use it.
- Do not use `#[allow(clippy::too_many_arguments)]` on a normal function. Pass a
  request struct.
- Do not add a crate-level `#![allow(...)]` in a library. Put workspace policy
  in `[workspace.lints]` and let CI deny warnings.
- Review the allow list in MSW-145. A new allow in a pull request is part of the
  diff and the pull request body.

## Lint expectations

MSW-145 adds the config. The gate is:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
cargo deny check
typos
cargo test --workspace
```

| Setting | Value |
|---|---|
| Clippy groups | default, `pedantic`, plus the restriction lints below |
| Clippy nursery | off (D-082) |
| Warnings | denied in CI |
| Targets | `--all-targets` |
| Features | `--all-features` |
| Toolchain | moving stable; MSRV 1.90 |
| Formatting | `rustfmt` with `rustfmt.toml` |
| Dependency policy | `cargo-deny`: advisories, bans, licenses, sources |
| Spelling | `typos` |
| Docs | `-D warnings` |

Restriction lints:

- `clippy::unwrap_used`
- `clippy::expect_used`
- `clippy::panic`
- `clippy::todo`
- `clippy::unimplemented`
- `clippy::indexing_slicing`
- `clippy::dbg_macro`
- `clippy::print_stdout` and `clippy::print_stderr` for libraries
- `clippy::map_err_ignore`
- `clippy::cognitive_complexity`

`clippy::too_many_lines` is in the pedantic group, so the body length limit
comes from that group and `too-many-lines-threshold`.

`clippy.toml` sets the thresholds from "Function shape":
`too-many-arguments-threshold = 6`, `too-many-lines-threshold = 200`, and
`cognitive-complexity-threshold = 25`. The exact keys and the test allowances
land in MSW-145. Clippy reports `drain` at 37; `tick_deadlines` is below the
Clippy threshold. The 205 and 169 values in "Function shape" are the
code-health survey's Sonar-style metric, not Clippy's.

Rules:

- The first pedantic pass is large. The survey counted 3,669 findings. Fix them
  or add a narrow allow with a reason and an issue.
- A new stable Rust release can add a lint. The bump pull request fixes it or
  records a narrow allow. Do not pin an older compiler to hide a lint.
- `cargo deny` runs on the committed `Cargo.lock`. An advisory ignore has an id.
  Put the issue in `reason` and the review date in `expiry`.
- `typos` runs on source, docs, and identifiers. Add a word to the allowlist
  only with a reason.
- `cargo fmt` and `clippy` are not optional. A formatting-only change is its
  own commit when it touches unrelated files.
- The lint job does not run the test suite or produce release artifacts. The
  Rust CI job owns those.
- `scripts/check.sh` remains the local full check. The lint commands above are
  the fast subset.

## Deferred structural work

D-084 routes these refactors to MSW-140. The tracker issue MSW-140 is the
dead-code cleanup and minimization review, not the split. The key is stale.
This table is the contract. MSW-148 audits it. Correct D-084 or open a
dedicated issue before MSW-145 starts. Do not skip the work because the key is
wrong.

These refactors are decided. Do not hide them with an allow or a larger file.

| Item | Current | Target |
|---|---|---|
| engine split | done (D-119): ten modules in `engine/` | modules by use case: event, roster, plan, round, deadline, reveal, commitment |
| host split | done (D-119): nine modules in `host/` | modules by view and DTO: setup, people, plan, round, reveal, audit, settings |
| settings enums | eight `Option<String>` fields; seven are modes and one is a wall-clock time | typed enums for the seven modes and a validated local time for `queue_release_time` |
| clock | engine `Clock` and Discord `Clock` | one `Clock` port for `now` and sleep |
| delivery | `drain` is split into `decode_row`, `send_row`, and `record_row`; `send_row` 158 lines, `record_row` 137 lines | one delivery path with small steps |

`repos.rs` is 3,479 lines and `crates/swap-engine/src/inbound.rs` is 1,728
lines. They are monitored hot spots. A change that adds a new section to them
needs a module split first.

## Survey baseline

The snapshot is code at `01d04c8` on 2026-11-28. This table is a target, not an
excuse. MSW-145 closes the lint gap. The deferred structural table closes the
size and complexity gaps.

| Metric | At `01d04c8` |
|---|---|
| Rust lines in `crates/` and `src-tauri/` | 55,894 |
| `engine.rs` | 6,438 lines |
| `host.rs` | 4,181 lines |
| `tick_deadlines` | 262 lines; Clippy below 25; Sonar 205 |
| `DeliveryWorker::drain` | 205 lines; Clippy 37; Sonar 169 |
| `unwrap` or `expect` lines outside `tests/` | 533 |
| `Result<_, String>` in `src-tauri` | 92 |
| Tauri commands | 50 |
| `open_db` calls in `host.rs` | 41 |
| clocks | 2 |
| stringly `Option<String>` settings | 9 |
| Clippy pedantic findings (D-082 baseline) | 3,669 |

## Review checklist

- [ ] The dependency direction holds.
- [ ] A new public item has a reason and a doc comment.
- [ ] An error keeps its source and its context.
- [ ] No new panic, index, or narrowing cast.
- [ ] Time has a unit and a zone; the clock is injected.
- [ ] A multi-write command has one immediate transaction.
- [ ] An enum in SQLite has a CHECK and a codec.
- [ ] The function stays within the shape limits.
- [ ] A new rule has a test, and a bug fix has a regression test.
- [ ] A suppression has a reason and an issue.
- [ ] The structural work stays in the deferred table, not in a larger file.
