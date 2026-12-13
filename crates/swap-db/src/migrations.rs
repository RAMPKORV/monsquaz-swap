use rusqlite::Connection;

use crate::db::DbError;

/// Migration 001: the initial event, roster, track, assignment, file, and audit
/// schema. Enums are stored as snake_case strings and validated by the codec.
pub const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE events (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    state TEXT NOT NULL,
    seed INTEGER NOT NULL,
    settings_json TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE participants (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    role TEXT NOT NULL,
    membership TEXT NOT NULL,
    readiness TEXT NOT NULL,
    timezone TEXT NOT NULL,
    max_handoffs INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, user_id)
) STRICT;

CREATE TABLE tracks (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    code TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    state TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, code)
) STRICT;

CREATE TABLE assignments (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    track_code TEXT NOT NULL,
    participant_id TEXT NOT NULL,
    round INTEGER NOT NULL,
    status TEXT NOT NULL,
    offered_at INTEGER NOT NULL,
    claimed_at INTEGER,
    due_at INTEGER,
    submitted_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (event_id, track_code) REFERENCES tracks(event_id, code) ON DELETE CASCADE,
    FOREIGN KEY (event_id, participant_id) REFERENCES participants(event_id, user_id) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX one_active_assignment_per_track
    ON assignments(event_id, track_code)
    WHERE status IN ('offered', 'claimed', 'overdue');

CREATE UNIQUE INDEX one_active_assignment_per_person
    ON assignments(event_id, participant_id)
    WHERE status IN ('offered', 'claimed', 'overdue');

CREATE TABLE seen_pairs (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    track_code TEXT NOT NULL,
    participant_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    first_seen_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, track_code, participant_id)
) STRICT;

CREATE TABLE files (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    track_code TEXT NOT NULL,
    version INTEGER NOT NULL,
    holder_id TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    size INTEGER NOT NULL,
    extension TEXT NOT NULL,
    storage_path TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (event_id, track_code, version),
    FOREIGN KEY (event_id, track_code) REFERENCES tracks(event_id, code) ON DELETE CASCADE
) STRICT;

CREATE TABLE audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    subject TEXT,
    detail_json TEXT NOT NULL DEFAULT '{}',
    prev_hash TEXT,
    hash TEXT NOT NULL
) STRICT;

CREATE TABLE dm_cursors (
    user_id TEXT PRIMARY KEY,
    channel_id TEXT NOT NULL,
    last_seen_message_id TEXT,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT;

CREATE INDEX participants_by_event ON participants(event_id);
CREATE INDEX tracks_by_event ON tracks(event_id);
CREATE INDEX assignments_by_event_round ON assignments(event_id, round);
CREATE INDEX seen_pairs_by_event ON seen_pairs(event_id);
CREATE INDEX files_by_track ON files(event_id, track_code, version);
CREATE INDEX audit_by_event ON audit_log(event_id, at);
"#,
    r#"
-- Migration 002: committed schedule plans and one seed track per owner.
CREATE UNIQUE INDEX one_track_per_owner ON tracks(event_id, owner_id);

CREATE TABLE plan_versions (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    seed INTEGER NOT NULL,
    rounds INTEGER NOT NULL,
    settings_json TEXT NOT NULL,
    commitment TEXT NOT NULL,
    committed_at INTEGER NOT NULL,
    reason TEXT,
    PRIMARY KEY (event_id, version)
) STRICT;

CREATE TABLE plan_assignments (
    event_id TEXT NOT NULL,
    plan_version INTEGER NOT NULL,
    round INTEGER NOT NULL,
    track_code TEXT NOT NULL,
    participant_id TEXT NOT NULL,
    PRIMARY KEY (event_id, plan_version, round, track_code),
    FOREIGN KEY (event_id, plan_version)
        REFERENCES plan_versions(event_id, version) ON DELETE CASCADE,
    FOREIGN KEY (event_id, track_code)
        REFERENCES tracks(event_id, code) ON DELETE CASCADE,
    FOREIGN KEY (event_id, participant_id)
        REFERENCES participants(event_id, user_id) ON DELETE CASCADE
) STRICT;

CREATE INDEX plan_assignments_by_round
    ON plan_assignments(event_id, plan_version, round);
"#,
    r#"
-- Migration 003: keep the untouched original and the delivery blob.
ALTER TABLE files ADD COLUMN original_sha256 TEXT;
ALTER TABLE files ADD COLUMN original_storage_path TEXT;
ALTER TABLE files ADD COLUMN audio_verified INTEGER NOT NULL DEFAULT 0;
ALTER TABLE files ADD COLUMN scrub_summary_json TEXT NOT NULL DEFAULT '{}';
"#,
    r#"
-- Migration 004: durable delivery outbox. The id is the dedupe key.
CREATE TABLE deliveries (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    payload BLOB NOT NULL,
    status TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    sent_at INTEGER,
    last_error TEXT
) STRICT;

CREATE INDEX deliveries_pending ON deliveries(status, created_at);

CREATE TABLE processed_attachments (
    user_id TEXT NOT NULL,
    message_id TEXT NOT NULL,
    attachment_id TEXT NOT NULL,
    processed_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, message_id, attachment_id)
) STRICT;
"#,
    r#"
-- Migration 005: separate recipient index for privacy deletion, and an
-- outbound DM cursor that cannot consume inbound attachments.
ALTER TABLE deliveries ADD COLUMN recipient_id TEXT;
CREATE INDEX deliveries_by_recipient ON deliveries(recipient_id);
ALTER TABLE dm_cursors ADD COLUMN last_sent_message_id TEXT;
"#,
    r#"
-- Migration 006: retried rows move behind untouched rows in one pass.
CREATE INDEX deliveries_pending_updated ON deliveries(status, updated_at);
"#,
    r#"
-- Migration 007: soft deadlines, reminders, extensions, host decisions.
CREATE TABLE assignment_deadlines (
    assignment_id TEXT PRIMARY KEY REFERENCES assignments(id) ON DELETE CASCADE,
    extension_count INTEGER NOT NULL DEFAULT 0,
    reminded_50 INTEGER NOT NULL DEFAULT 0,
    reminded_80 INTEGER NOT NULL DEFAULT 0,
    reminded_95 INTEGER NOT NULL DEFAULT 0,
    deadline_reminded INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE host_decisions (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    assignment_id TEXT REFERENCES assignments(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    requested_hours INTEGER,
    created_at INTEGER NOT NULL,
    decided_at INTEGER,
    reason TEXT
) STRICT;

CREATE INDEX host_decisions_open ON host_decisions(event_id, status);
"#,
    r#"
CREATE TABLE track_titles (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    track_code TEXT NOT NULL,
    title TEXT NOT NULL,
    set_by TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, track_code)
) STRICT;

CREATE TABLE track_comments (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    track_code TEXT NOT NULL,
    participant_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    body TEXT NOT NULL,
    redacted_at INTEGER,
    created_at INTEGER NOT NULL
) STRICT;

CREATE INDEX track_comments_track ON track_comments(event_id, track_code, created_at);
"#,
    r#"
-- Migration 008: classic round model. R1 is the seed round and exchange
-- assignments keep their zero-based exchange index. The round table uses the
-- display number: R1 seed, R2..RN exchanges.
ALTER TABLE events ADD COLUMN round_model INTEGER NOT NULL DEFAULT 0;
ALTER TABLE events ADD COLUMN secret_hex TEXT;
ALTER TABLE events ADD COLUMN seed_round_closed_at INTEGER;
ALTER TABLE plan_versions ADD COLUMN voided_at INTEGER;
ALTER TABLE plan_versions ADD COLUMN nonce TEXT;
ALTER TABLE plan_versions ADD COLUMN pack_id TEXT;
ALTER TABLE plan_versions ADD COLUMN commitment_recipe TEXT NOT NULL DEFAULT 'v1';
ALTER TABLE assignments ADD COLUMN extension_secs INTEGER NOT NULL DEFAULT 0;
ALTER TABLE assignment_deadlines ADD COLUMN reminder_epoch INTEGER NOT NULL DEFAULT 0;

CREATE TABLE event_rounds (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    round_no INTEGER NOT NULL CHECK (round_no >= 1),
    kind TEXT NOT NULL CHECK (kind IN ('seed', 'exchange')),
    status TEXT NOT NULL CHECK (status IN ('planned', 'open', 'closed', 'cancelled')),
    opened_at INTEGER,
    closed_at INTEGER,
    deadline_at INTEGER,
    original_deadline_at INTEGER,
    final INTEGER NOT NULL DEFAULT 0,
    deadline_moves INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (event_id, round_no)
) STRICT;

CREATE UNIQUE INDEX one_open_round_per_event
    ON event_rounds(event_id) WHERE status = 'open';
CREATE INDEX event_rounds_by_status ON event_rounds(event_id, status);

CREATE TABLE packs (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    size INTEGER NOT NULL,
    storage_path TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    locked_at INTEGER
) STRICT;

CREATE UNIQUE INDEX one_pack_per_event ON packs(event_id);

CREATE TABLE plan_seed_owners (
    event_id TEXT NOT NULL,
    plan_version INTEGER NOT NULL,
    track_code TEXT NOT NULL,
    owner_id TEXT NOT NULL,
    PRIMARY KEY (event_id, plan_version, track_code),
    FOREIGN KEY (event_id, plan_version)
        REFERENCES plan_versions(event_id, version) ON DELETE CASCADE
) STRICT;

CREATE TABLE late_seeds (
    id TEXT NOT NULL,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    timezone TEXT NOT NULL,
    max_handoffs INTEGER NOT NULL,
    track_code TEXT NOT NULL,
    filename TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    original_sha256 TEXT NOT NULL,
    size INTEGER NOT NULL,
    extension TEXT NOT NULL,
    storage_path TEXT NOT NULL,
    original_storage_path TEXT,
    audio_verified INTEGER NOT NULL DEFAULT 0,
    scrub_summary_json TEXT NOT NULL DEFAULT '{}',
    status TEXT NOT NULL CHECK (status IN ('pending', 'accepted', 'rejected')),
    created_at INTEGER NOT NULL,
    decided_at INTEGER,
    PRIMARY KEY (event_id, id),
    UNIQUE (event_id, user_id)
) STRICT;

CREATE INDEX late_seeds_pending ON late_seeds(event_id, status, created_at);
"#,
    r#"
-- Migration 009: projected reveal time. Planned round rows shift with a
-- forward deadline move.
ALTER TABLE events ADD COLUMN reveal_at INTEGER;
"#,
    r#"
-- Migration 010: participant away ranges. Times are UTC seconds.
CREATE TABLE participant_availability (
    id TEXT NOT NULL,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    participant_id TEXT NOT NULL,
    starts_at INTEGER NOT NULL,
    ends_at INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('away', 'paused')),
    note TEXT,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, id),
    FOREIGN KEY (event_id, participant_id)
        REFERENCES participants(event_id, user_id) ON DELETE CASCADE
) STRICT;

CREATE INDEX availability_by_window
    ON participant_availability(event_id, starts_at, ends_at);
"#,
    r#"
-- Migration 011: database guards for the scheduling invariants (MSW-081).
-- Migration 001 already keeps one active assignment per track and per person
-- with partial unique indexes over 'offered', 'claimed', and 'overdue'.
-- A seen pair now remembers the assignment that made it seen, so a retry of
-- the same assignment is a no-op and a second assignment fails loudly.
ALTER TABLE seen_pairs ADD COLUMN assignment_id TEXT;

UPDATE seen_pairs SET assignment_id = (
    SELECT a.id FROM assignments a
    WHERE a.event_id = seen_pairs.event_id
      AND a.track_code = seen_pairs.track_code
      AND a.participant_id = seen_pairs.participant_id
      AND (a.claimed_at IS NOT NULL
           OR a.status IN ('claimed', 'overdue', 'submitted', 'skipped_after_claim'))
    ORDER BY a.offered_at, a.id
    LIMIT 1
);

CREATE TRIGGER assignments_no_own_track_insert
BEFORE INSERT ON assignments
WHEN EXISTS (
    SELECT 1 FROM tracks
    WHERE event_id = NEW.event_id AND code = NEW.track_code AND owner_id = NEW.participant_id
)
BEGIN
    SELECT RAISE(ABORT, 'own track assignment refused');
END;

CREATE TRIGGER assignments_no_own_track_update
BEFORE UPDATE OF participant_id, track_code ON assignments
WHEN EXISTS (
    SELECT 1 FROM tracks
    WHERE event_id = NEW.event_id AND code = NEW.track_code AND owner_id = NEW.participant_id
)
BEGIN
    SELECT RAISE(ABORT, 'own track assignment refused');
END;

CREATE TRIGGER plan_assignments_no_own_track_insert
BEFORE INSERT ON plan_assignments
WHEN EXISTS (
    SELECT 1 FROM tracks
    WHERE event_id = NEW.event_id AND code = NEW.track_code AND owner_id = NEW.participant_id
)
BEGIN
    SELECT RAISE(ABORT, 'own track plan row refused');
END;

CREATE TRIGGER plan_assignments_no_own_track_update
BEFORE UPDATE OF participant_id, track_code ON plan_assignments
WHEN EXISTS (
    SELECT 1 FROM tracks
    WHERE event_id = NEW.event_id AND code = NEW.track_code AND owner_id = NEW.participant_id
)
BEGIN
    SELECT RAISE(ABORT, 'own track plan row refused');
END;

-- A fill-in chain offers one stranded classic slot to one person at a time
-- (MSW-083). The row survives a restart. The round is the exchange index.
CREATE TABLE fill_in_chains (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    track_code TEXT NOT NULL,
    round INTEGER NOT NULL,
    flow TEXT NOT NULL CHECK (flow IN ('auto_chain', 'host_list')),
    host_list_json TEXT NOT NULL DEFAULT '[]',
    tried_json TEXT NOT NULL DEFAULT '[]',
    offers INTEGER NOT NULL DEFAULT 0,
    current_assignment_id TEXT,
    status TEXT NOT NULL CHECK (status IN ('active', 'filled', 'exhausted', 'cancelled')),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (event_id, track_code) REFERENCES tracks(event_id, code) ON DELETE CASCADE
) STRICT;

CREATE UNIQUE INDEX one_active_chain_per_slot
    ON fill_in_chains(event_id, track_code, round) WHERE status = 'active';
"#,
    r#"
-- Migration 012: the host can restore a participant who left (D-051).
-- The bot asks the person once. Only a confirm makes the person active again.
-- A cancelled delivery is a row that the leave stopped before the send.
CREATE TABLE restore_requests (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    requested_at INTEGER NOT NULL,
    status TEXT NOT NULL
        CHECK (status IN ('pending', 'accepted', 'declined', 'cancelled')),
    answered_at INTEGER,
    PRIMARY KEY (event_id, user_id, requested_at)
) STRICT;

CREATE UNIQUE INDEX one_pending_restore
    ON restore_requests(event_id, user_id) WHERE status = 'pending';
"#,
    r#"
-- Migration 013: separate claim and edit deadlines for fill-ins (D-069), a
-- database guard for the seen pair (MSW-082), and restore requests that can be
-- asked again in the same second (MSW-109).
ALTER TABLE assignments ADD COLUMN claim_deadline_at INTEGER;

UPDATE assignments SET claim_deadline_at = due_at;

-- A seen pair is never assigned again. A retry of the same assignment id is
-- allowed: the pair points at that assignment, or the engine rolls the whole
-- transaction back.
CREATE TRIGGER assignments_no_seen_pair_insert
BEFORE INSERT ON assignments
WHEN EXISTS (
    SELECT 1 FROM seen_pairs
    WHERE event_id = NEW.event_id
      AND track_code = NEW.track_code
      AND participant_id = NEW.participant_id
      AND (assignment_id IS NULL OR assignment_id <> NEW.id)
)
BEGIN
    SELECT RAISE(ABORT, 'seen pair assignment refused');
END;

CREATE TRIGGER assignments_no_seen_pair_update
BEFORE UPDATE OF participant_id, track_code, status ON assignments
WHEN EXISTS (
    SELECT 1 FROM seen_pairs
    WHERE event_id = NEW.event_id
      AND track_code = NEW.track_code
      AND participant_id = NEW.participant_id
      AND (assignment_id IS NULL OR assignment_id <> NEW.id)
)
BEGIN
    SELECT RAISE(ABORT, 'seen pair assignment refused');
END;

-- The reverse direction is scoped to a new active or claimable assignment.
-- Historical skipped-before-claim, expired, and submitted rows may legally
-- share a pair with a later seen row.
CREATE TRIGGER seen_pairs_no_active_assignment_insert
BEFORE INSERT ON seen_pairs
WHEN EXISTS (
    SELECT 1 FROM assignments
    WHERE event_id = NEW.event_id
      AND track_code = NEW.track_code
      AND participant_id = NEW.participant_id
      AND status IN ('offered', 'claimed', 'overdue')
      AND (NEW.assignment_id IS NULL OR id <> NEW.assignment_id)
)
BEGIN
    SELECT RAISE(ABORT, 'seen pair for an active assignment refused');
END;

CREATE TRIGGER seen_pairs_no_active_assignment_update
BEFORE UPDATE OF participant_id, track_code, assignment_id ON seen_pairs
WHEN EXISTS (
    SELECT 1 FROM assignments
    WHERE event_id = NEW.event_id
      AND track_code = NEW.track_code
      AND participant_id = NEW.participant_id
      AND status IN ('offered', 'claimed', 'overdue')
      AND (NEW.assignment_id IS NULL OR id <> NEW.assignment_id)
)
BEGIN
    SELECT RAISE(ABORT, 'seen pair for an active assignment refused');
END;

-- The old primary key (event, user, requested_at) refused a second request in
-- the same second. The row id is the key now; one pending request per person
-- remains.
CREATE TABLE restore_requests_v2 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    requested_at INTEGER NOT NULL,
    status TEXT NOT NULL
        CHECK (status IN ('pending', 'accepted', 'declined', 'cancelled')),
    answered_at INTEGER
) STRICT;

INSERT INTO restore_requests_v2 (event_id, user_id, requested_at, status, answered_at)
SELECT event_id, user_id, requested_at, status, answered_at FROM restore_requests;

DROP TABLE restore_requests;
ALTER TABLE restore_requests_v2 RENAME TO restore_requests;

CREATE UNIQUE INDEX one_pending_restore
    ON restore_requests(event_id, user_id) WHERE status = 'pending';
CREATE INDEX restore_requests_by_user ON restore_requests(event_id, user_id);
"#,
    r#"
-- Migration 014: async expiry protection and claim reminders (MSW-084..086).
-- The expired pair is explicit. An expiry never writes the seen ledger. The
-- policy (never, after cooldown, last resort, host) reads this table.
CREATE TABLE expired_pairs (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    track_code TEXT NOT NULL,
    participant_id TEXT NOT NULL,
    expiries INTEGER NOT NULL DEFAULT 1 CHECK (expiries >= 1),
    last_expired_at INTEGER NOT NULL,
    cooldown_until INTEGER,
    last_assignment_id TEXT,
    PRIMARY KEY (event_id, track_code, participant_id),
    FOREIGN KEY (event_id, track_code)
        REFERENCES tracks(event_id, code) ON DELETE CASCADE,
    FOREIGN KEY (event_id, participant_id)
        REFERENCES participants(event_id, user_id) ON DELETE CASCADE
) STRICT;

CREATE INDEX expired_pairs_by_participant
    ON expired_pairs(event_id, participant_id);

-- Backfill the pairs that expired before this migration. The default
-- re-offer rule is never, so these pairs must not come back.
INSERT INTO expired_pairs
    (event_id, track_code, participant_id, expiries, last_expired_at,
     cooldown_until, last_assignment_id)
SELECT event_id, track_code, participant_id, COUNT(*),
       MAX(COALESCE(claim_deadline_at, due_at, updated_at)), NULL, MAX(id)
FROM assignments
WHERE status = 'expired'
GROUP BY event_id, track_code, participant_id;

-- Backfill the strikes and the pause state from the expired history of async
-- events only. Classic records only the pair and never a participant state:
-- classic has no participant cooldown or pause. The migration cannot know
-- whether an async participant resumed, so it keeps the protection and pauses
-- a participant with two or more expiries again. The host can resume the
-- person. Strikes and the cooldown live per participant per event. Resume
-- deletes the row. The row is not a substitute for expired_pairs: one records
-- the person state, the other records the pair state.
CREATE TABLE participant_expiry_state (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    participant_id TEXT NOT NULL,
    strikes INTEGER NOT NULL DEFAULT 0 CHECK (strikes >= 0),
    cooldown_until INTEGER,
    paused_at INTEGER,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, participant_id),
    FOREIGN KEY (event_id, participant_id)
        REFERENCES participants(event_id, user_id) ON DELETE CASCADE
) STRICT;

INSERT INTO participant_expiry_state
    (event_id, participant_id, strikes, cooldown_until, paused_at, updated_at)
SELECT assignments.event_id, assignments.participant_id, COUNT(*), NULL,
       CASE WHEN COUNT(*) >= 2
            THEN MAX(COALESCE(assignments.claim_deadline_at, assignments.due_at, assignments.updated_at)) END,
       MAX(COALESCE(assignments.claim_deadline_at, assignments.due_at, assignments.updated_at))
FROM assignments
JOIN events ON events.id = assignments.event_id
WHERE assignments.status = 'expired'
  AND json_extract(events.settings_json, '$.mode') = 'async'
GROUP BY assignments.event_id, assignments.participant_id;

UPDATE participants
SET readiness = 'paused'
WHERE EXISTS (
    SELECT 1 FROM participant_expiry_state state
    JOIN events ON events.id = state.event_id
    WHERE state.event_id = participants.event_id
      AND state.participant_id = participants.user_id
      AND state.strikes >= 2
      AND json_extract(events.settings_json, '$.mode') = 'async'
);

-- One claim reminder for each offer. A claim changes the status, so the
-- reminder stops. A new offer is a new assignment and a new reminder.
ALTER TABLE assignments ADD COLUMN claim_reminded_at INTEGER;
"#,
    r#"
-- Retry backoff for the outbox. A row is due when next_attempt_at <= now.
-- retry_since is the first transient failure; the retry window starts there.
-- The fallback thread is stored before the post, so a retry reuses it.
ALTER TABLE deliveries ADD COLUMN next_attempt_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE deliveries ADD COLUMN retry_since INTEGER;
ALTER TABLE deliveries ADD COLUMN fallback_thread_id TEXT;
"#,
    r#"
-- Migration 016: the outage window of a welcome-back card (D-054). The card
-- is a host decision of kind 'outage'. Deadlines in (offline_from,
-- offline_to] wait for the host while the card is open.
CREATE TABLE outage_holds (
    decision_id TEXT PRIMARY KEY REFERENCES host_decisions(id) ON DELETE CASCADE,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    offline_from INTEGER NOT NULL,
    offline_to INTEGER NOT NULL CHECK (offline_to > offline_from)
) STRICT;
"#,
    r#"
-- Migration 017: the host adds a file for a participant (MSW-201). The source
-- tells a host-added version from a participant upload. late_by_host marks a
-- turn the host resolved after its deadline; the deadline itself stays.
ALTER TABLE files ADD COLUMN source TEXT NOT NULL DEFAULT 'participant';
ALTER TABLE assignments ADD COLUMN late_by_host INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- Migration 018: quiet hours can defer a reminder step (MSW-251). The flag
-- tells the next awake tick to send the latest step once and name the reason.
ALTER TABLE assignment_deadlines ADD COLUMN reminder_deferred INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- Migration 019: the audit entry for a deleted event survives the event
-- (MSW-152). The audit log keeps its event id, but no longer cascades from
-- the event row. Deleting an event removes the other entries itself and
-- appends one entry that names the actor, the time, and the event id.
CREATE TABLE audit_log_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    event_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    subject TEXT,
    detail_json TEXT NOT NULL DEFAULT '{}',
    prev_hash TEXT,
    hash TEXT NOT NULL
) STRICT;

INSERT INTO audit_log_new
    (id, event_id, at, actor, action, subject, detail_json, prev_hash, hash)
SELECT id, event_id, at, actor, action, subject, detail_json, prev_hash, hash
FROM audit_log;

DROP TABLE audit_log;
ALTER TABLE audit_log_new RENAME TO audit_log;

CREATE INDEX audit_by_event ON audit_log(event_id, at);
-- Migration 020: a refused seed raises one host alert (MSW-258). The key is
-- the participant, the track, and the reason, so a retry storm keeps one row.
-- The seed text and the reason never reach the participant-facing card.
CREATE TABLE seed_refusals (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    track_code TEXT NOT NULL DEFAULT '',
    reason_code TEXT NOT NULL,
    display_name TEXT NOT NULL,
    filename TEXT NOT NULL,
    reason TEXT NOT NULL,
    fix TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    resolved_at INTEGER,
    PRIMARY KEY (event_id, user_id, track_code, reason_code)
) STRICT;

CREATE INDEX seed_refusals_open ON seed_refusals(event_id) WHERE resolved_at IS NULL;
"#,
    r#"
-- Migration 020: rewind with extra material (D-053, MSW-111). A rewind appends
-- a new version that copies an earlier basis. The version it replaces stays in
-- the chain as extra material (a credited B-side). basis_version names the
-- copied version; it is NULL for a normal upload.
ALTER TABLE files ADD COLUMN basis_version INTEGER;
ALTER TABLE files ADD COLUMN extra_material INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- Migration 022: the host links a second account to one participant
-- (D-058, MSW-116). The link is a host decision, so the row keeps its
-- history: an unlink sets unlinked_at and leaves the seen ledger alone. An
-- account is the main account of one link and the second account of none.
CREATE TABLE alt_links (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    participant_id TEXT NOT NULL,
    linked_id TEXT NOT NULL,
    linked_at INTEGER NOT NULL,
    unlinked_at INTEGER,
    PRIMARY KEY (event_id, participant_id, linked_id),
    CHECK (participant_id <> linked_id)
) STRICT;

CREATE UNIQUE INDEX one_open_link_per_participant
    ON alt_links(event_id, participant_id) WHERE unlinked_at IS NULL;
CREATE UNIQUE INDEX one_open_link_per_account
    ON alt_links(event_id, linked_id) WHERE unlinked_at IS NULL;
CREATE INDEX alt_links_by_event ON alt_links(event_id);
"#,
    r#"
-- Migration 023: the host quarantines a delivered version (MSW-127). The
-- version leaves the chain but its bytes stay in the content store. An open
-- row (released_at NULL) hides the version. Unquarantine sets released_at, so
-- the row keeps the history and the audit log names both actions.
CREATE TABLE file_quarantines (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    track_code TEXT NOT NULL,
    version INTEGER NOT NULL,
    reason TEXT NOT NULL,
    quarantined_at INTEGER NOT NULL,
    released_at INTEGER,
    PRIMARY KEY (event_id, track_code, version),
    FOREIGN KEY (event_id, track_code) REFERENCES tracks(event_id, code) ON DELETE CASCADE
) STRICT;

CREATE INDEX file_quarantines_open
    ON file_quarantines(event_id, track_code) WHERE released_at IS NULL;
"#,
    r#"
-- Migration 024: co-hosts (MSW-117). One row per invited Discord user. A row
-- moves from invited to active, declined, expired, or revoked. The command
-- re-reads the row on every execute, so a revoke stops an action on screen.
CREATE TABLE co_hosts (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    status TEXT NOT NULL,
    invited_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    accepted_at INTEGER,
    revoked_at INTEGER,
    PRIMARY KEY (event_id, user_id)
) STRICT;

CREATE INDEX co_hosts_active ON co_hosts(event_id, status);
"#,
    r#"
-- Migration 026: one decision card per co-host (MSW-266). The row is the
-- dedupe record and the card state: open, decided, refused, or closed. The
-- custom id carries the short card id, so a press never needs a long token.
CREATE TABLE cohost_cards (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    decision_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    card_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, decision_id, user_id)
) STRICT;

CREATE UNIQUE INDEX cohost_cards_card_id ON cohost_cards(event_id, card_id);
CREATE INDEX cohost_cards_open ON cohost_cards(event_id, user_id, status);
"#,
    r#"
-- Migration 025: the track state Pool is now AwaitingHandoff (MSW-181). A
-- missed track goes to the next holder, so the state does not mean a pool.
-- The codec also reads the old text; this migration rewrites the stored rows.
UPDATE tracks SET state = 'awaiting_handoff' WHERE state = 'pool';
"#,
    r#"
-- Migration 026: the messages that never left the bot during a gateway
-- window (MSW-270). The welcome-back card names them, one row per person.
CREATE TABLE outage_undelivered (
    decision_id TEXT NOT NULL REFERENCES host_decisions(id) ON DELETE CASCADE,
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    line TEXT NOT NULL,
    PRIMARY KEY (decision_id, user_id)
) STRICT;
"#,
    r#"
-- Migration 027: the measured facts of one delivered file (D-102, MSW-292).
-- The facts are a property of the delivered bytes, so the key is the content
-- hash: a rewind and an accepted late seed reuse the row of their bytes. The
-- host-only change summary reads these rows; it is never stored as a
-- sentence. A fact that the format or the sidecar cannot supply stays NULL.
-- A file with no row reads as "not measured".
CREATE TABLE version_facts (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    sha256 TEXT NOT NULL,
    duration_ms INTEGER,
    size INTEGER,
    patterns INTEGER,
    orders INTEGER,
    channels INTEGER,
    instruments INTEGER,
    samples INTEGER,
    samples_json TEXT,
    instruments_json TEXT,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, sha256)
) STRICT;
"#,
    r#"
-- Migration 028: the block lists and the hidden credits (D-110, MSW-304).
-- A block with no event covers every event of this host. scope_key makes one
-- block per scope and account: SQLite treats two NULLs as distinct.
CREATE TABLE blocks (
    event_id TEXT REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    display_name TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    scope_key TEXT GENERATED ALWAYS AS (COALESCE(event_id, '')) VIRTUAL,
    UNIQUE (scope_key, user_id)
) STRICT;

CREATE INDEX blocks_user ON blocks(user_id);

-- The people whose name the public credits of one event leave out. The ban
-- dialog sets it; the host app still shows the real name.
CREATE TABLE hidden_credits (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, user_id)
) STRICT;
"#,
    r#"
-- Migration 029: one private fallback thread per participant (D-110 follow-up).
-- A closed DM used to create a new thread for every delivery row; the person
-- then had several identical threads and the bot could not tell where the
-- replies belonged. One row per person and event is the durable channel.
CREATE TABLE fallback_threads (
    event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (event_id, user_id),
    UNIQUE (thread_id)
) STRICT;
"#,
    r#"
-- Migration 030: D-123. A participant's file that arrives after the deadline
-- but before the round moves on counts; `arrived_late` marks the turn so the
-- host sees it. `step_in` is the participant's opt-in from the track card:
-- a person who stepped in ranks higher for fill-ins.
ALTER TABLE assignments ADD COLUMN arrived_late INTEGER NOT NULL DEFAULT 0;
ALTER TABLE participants ADD COLUMN step_in INTEGER NOT NULL DEFAULT 0;
"#,
    r#"
-- Migration 031: D-127. Before `fallback_threads`, the private thread id
-- lived only on a delivery row. Backfill the durable table so an upgraded or
-- restored participant can still send a file from the thread.
INSERT OR IGNORE INTO fallback_threads (event_id, user_id, thread_id, created_at)
SELECT d.event_id, d.recipient_id, d.fallback_thread_id, MAX(d.updated_at)
FROM deliveries d
WHERE d.fallback_thread_id IS NOT NULL AND d.fallback_thread_id <> ''
  AND d.recipient_id IS NOT NULL
GROUP BY d.event_id, d.recipient_id;
"#,
    r#"
-- Migration 032: the host's album art. One image per event. The bytes live in
-- the content store; the row holds the disclosure and the file facts.
CREATE TABLE event_album_art (
    event_id TEXT PRIMARY KEY REFERENCES events(id) ON DELETE CASCADE,
    filename TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    size INTEGER NOT NULL,
    storage_path TEXT NOT NULL,
    extension TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;
"#,
];

pub const LATEST_VERSION: i64 = MIGRATIONS.len() as i64;

pub fn migrate(conn: &mut Connection) -> Result<(), DbError> {
    let found = schema_version(conn)?;
    if found > LATEST_VERSION {
        return Err(DbError::SchemaTooNew {
            found,
            supported: LATEST_VERSION,
        });
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(found as usize) {
        // Many host commands open a new database at the same time on the
        // first launch. Take the write lock first, then check the version
        // again, so only one connection applies each migration.
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if schema_version(&tx)? > index as i64 {
            continue;
        }
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (index + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

pub fn schema_version(conn: &Connection) -> Result<i64, DbError> {
    Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?)
}
