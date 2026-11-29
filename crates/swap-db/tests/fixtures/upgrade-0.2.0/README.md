# Upgrade fixture from v0.2.0

`monsquaz.sqlite` is a sanitized database that the v0.2.0 code wrote. It opens at
schema version 15 (`user_version = 15`). The current code must migrate it to
head, run an event step on it, and back it up and restore it.

## How it was produced

1. Extract the v0.2.0 tag (`d93233a7`) into `target/v020-src`:

   ```bash
   git archive v0.2.0 | tar -x -C target/v020-src
   ```

2. Copy `generator/gen_upgrade_fixture.rs` into
   `crates/swap-engine/examples/` in that tree. The example uses only the
   v0.2.0 API, so the migrations, the audit hashes, the track codes, and the
   plan commitment are the v0.2.0 code paths.

   ```bash
   cp generator/gen_upgrade_fixture.rs \
     target/v020-src/crates/swap-engine/examples/
   cd target/v020-src
   CARGO_TARGET_DIR=../v020-target TMPDIR=../tmp \
     cargo run -p swap-engine --example gen_upgrade_fixture -- ../fixture-out
   ```

3. The example builds a classic event, then exports a single file with
   `VACUUM INTO`, so the result has no WAL file and uses a rollback journal.

The example ran this sequence with `T0 = 1730000000`:

- `create_event_with_secret` for `fixture-020` ("Upgrade Fixture", seed 42,
  default `EventSettings`, a fixed test secret) and the host event setting;
- one pack row and one seed round;
- `join_with_seed` for two synthetic participants (`fixture-user-1`,
  `fixture-user-2`), with 43-byte synthetic `.it` seed files;
- `lock_roster`, `generate_schedule`, and `start_event`.

The event state is `active`. The plan is committed (version 1, one exchange
round, two `plan_assignments`) and the seed round is closed. The fixture is the
database a v0.2.0 host has just before the first exchange round opens. The test
opens that round, so the `assignments` rows appear after the migration.

## Contents

| Table | Rows |
|---|---|
| `events` | 1: `fixture-020`, state `active`, classic round model |
| `participants` | 2: `fixture-user-1`, `fixture-user-2`, `Europe/Stockholm` |
| `tracks` | 2: one seeded track per participant |
| `plan_versions` | 1: version 1, 1 round, recipe `v2` |
| `plan_assignments` | 2: one planned exchange row per participant |
| `event_rounds` | 2: seed round `closed`, exchange round 2 `planned` |
| `audit_log` | 2: seed round opened, and seed round closed with roster lock |
| `meta` | `host.current_event = fixture-020` |
| `files` | 2 seed delivery rows that point at the two seed blobs |
| `packs` | 1 pack row |
| `deliveries` | 2 pending seed-confirmation DMs, one per participant |
| `settings_json` | the default host settings of `EventSettings` |

`blobs/` holds the three content-addressed files that `files` and `packs`
reference. `claim` reads a track file and `create_backup` copies every
referenced blob, so the test needs them. Each blob is synthetic: a 16-byte pack
marker and two 43-byte module headers.

## Sanitization

No personal data is present:

- no Discord user id, guild id, channel id, message id, or bot token;
- the participants are named `Participant A` and `Participant B`;
- the seed bytes are repeated ASCII tags, not music;
- the timezone is a fixed zone, not a person's zone;
- the secret is the fixed test secret that `swap-engine` tests use.

The fixture is binary and must not be regenerated on a normal test run. When a
new migration lands, the same committed file must keep opening. Regenerate it
only to add a new shipped tag, and add the new file next to this one.
