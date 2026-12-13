use rusqlite::{Connection, OptionalExtension, Row, params};
use sha2::{Digest, Sha256};

use swap_core::{
    AssignmentStatus, EventState, Membership, Readiness, Role, RoundKind, RoundStatus, TrackState,
};

use crate::codec::{from_db, to_db};
use crate::db::DbError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRecord {
    pub id: String,
    pub name: String,
    pub state: EventState,
    pub seed: u64,
    pub settings_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

struct RawEvent {
    id: String,
    name: String,
    state: String,
    seed: i64,
    settings_json: String,
    created_at: i64,
    updated_at: i64,
}

impl TryFrom<RawEvent> for EventRecord {
    type Error = DbError;

    fn try_from(raw: RawEvent) -> Result<Self, DbError> {
        Ok(Self {
            id: raw.id,
            name: raw.name,
            state: from_db(&raw.state)?,
            seed: raw.seed as u64,
            settings_json: raw.settings_json,
            created_at: raw.created_at,
            updated_at: raw.updated_at,
        })
    }
}

fn row_to_raw_event(row: &Row<'_>) -> rusqlite::Result<RawEvent> {
    Ok(RawEvent {
        id: row.get(0)?,
        name: row.get(1)?,
        state: row.get(2)?,
        seed: row.get(3)?,
        settings_json: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

pub struct EventRepo;

impl EventRepo {
    pub fn insert(conn: &Connection, event: &EventRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO events
                (id, name, state, seed, settings_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                &event.id,
                &event.name,
                to_db(&event.state)?,
                event.seed as i64,
                &event.settings_json,
                event.created_at,
                event.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn active_for_user(
        conn: &Connection,
        user_id: &str,
    ) -> Result<Option<EventRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT e.id, e.name, e.state, e.seed, e.settings_json, e.created_at, e.updated_at
                 FROM events e
                 JOIN participants p ON p.event_id = e.id
                 WHERE p.user_id = ?1 AND p.membership = 'active'
                   AND e.state IN ('active', 'paused')
                 ORDER BY e.updated_at DESC LIMIT 1",
                params![user_id],
                row_to_raw_event,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }

    pub fn signup_event(conn: &Connection) -> Result<Option<EventRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT e.id, e.name, e.state, e.seed, e.settings_json, e.created_at,
                        e.updated_at
                 FROM events e
                 JOIN meta m ON m.value = e.id
                 WHERE m.key = 'host.current_event' AND e.state = 'signup'
                 LIMIT 1",
                [],
                row_to_raw_event,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }

    /// The current event while a person can join it: in Draft, before Round 1
    /// opens, or in signup while Round 1 is open (item 21). `signup_event`
    /// stays signup-only for the seed intake and the other callers.
    pub fn joinable_event(conn: &Connection) -> Result<Option<EventRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT e.id, e.name, e.state, e.seed, e.settings_json, e.created_at,
                        e.updated_at
                 FROM events e
                 JOIN meta m ON m.value = e.id
                 WHERE m.key = 'host.current_event' AND e.state IN ('draft', 'signup')
                 LIMIT 1",
                [],
                row_to_raw_event,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }

    pub fn list_active(conn: &Connection) -> Result<Vec<EventRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, name, state, seed, settings_json, created_at, updated_at
             FROM events WHERE state = 'active' ORDER BY created_at, id",
        )?;
        let rows = statement
            .query_map([], row_to_raw_event)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    /// The paused events, for the one piece of deadline work that still runs
    /// while the clock is frozen: a finished queue opens its title round
    /// (R11).
    pub fn list_paused(conn: &Connection) -> Result<Vec<EventRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, name, state, seed, settings_json, created_at, updated_at
             FROM events WHERE state = 'paused' ORDER BY created_at, id",
        )?;
        let rows = statement
            .query_map([], row_to_raw_event)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    pub fn open_for_user(conn: &Connection, user_id: &str) -> Result<Option<EventRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT e.id, e.name, e.state, e.seed, e.settings_json, e.created_at,
                        e.updated_at
                 FROM events e
                 JOIN participants p ON p.event_id = e.id
                 WHERE p.user_id = ?1
                   AND p.membership IN ('signed_up', 'seeded', 'active')
                   AND e.state NOT IN ('reveal', 'archived')
                 ORDER BY e.updated_at DESC LIMIT 1",
                params![user_id],
                row_to_raw_event,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }

    /// The revealed events that the person took part in, newest first.
    /// `/swap verify` sends the seal of one of them (D-043).
    pub fn revealed_for_user(
        conn: &Connection,
        user_id: &str,
    ) -> Result<Vec<EventRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT e.id, e.name, e.state, e.seed, e.settings_json, e.created_at, e.updated_at
             FROM events e
             JOIN participants p ON p.event_id = e.id
             WHERE p.user_id = ?1
               AND e.state IN ('reveal', 'archived')
             ORDER BY e.updated_at DESC, e.id",
        )?;
        let rows = statement.query_map(params![user_id], row_to_raw_event)?;
        rows.map(|row| row?.try_into()).collect()
    }

    /// The newest event that is not revealed or archived and that the person
    /// left (D-051).
    pub fn left_for_user(conn: &Connection, user_id: &str) -> Result<Option<EventRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT e.id, e.name, e.state, e.seed, e.settings_json, e.created_at,
                        e.updated_at
                 FROM events e
                 JOIN participants p ON p.event_id = e.id
                 WHERE p.user_id = ?1
                   AND p.membership = 'left'
                   AND e.state NOT IN ('reveal', 'archived')
                 ORDER BY e.updated_at DESC LIMIT 1",
                params![user_id],
                row_to_raw_event,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }

    /// The newest event that is not revealed or archived and that the host
    /// removed the person from (D-058). A removed person is not a leaver, so
    /// every copy path names the removal, not a leave.
    pub fn removed_for_user(
        conn: &Connection,
        user_id: &str,
    ) -> Result<Option<EventRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT e.id, e.name, e.state, e.seed, e.settings_json, e.created_at,
                        e.updated_at
                 FROM events e
                 JOIN participants p ON p.event_id = e.id
                 WHERE p.user_id = ?1
                   AND p.membership = 'removed'
                   AND e.state NOT IN ('reveal', 'archived')
                 ORDER BY e.updated_at DESC LIMIT 1",
                params![user_id],
                row_to_raw_event,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }

    pub fn get(conn: &Connection, id: &str) -> Result<Option<EventRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT id, name, state, seed, settings_json, created_at, updated_at
                 FROM events WHERE id = ?1",
                params![id],
                row_to_raw_event,
            )
            .optional()?;
        raw.map(EventRecord::try_from).transpose()
    }

    pub fn set_state(
        conn: &Connection,
        id: &str,
        state: EventState,
        updated_at: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE events SET state = ?1, updated_at = ?2 WHERE id = ?3",
            params![to_db(&state)?, updated_at, id],
        )?;
        Ok(changed > 0)
    }

    pub fn round_model(conn: &Connection, id: &str) -> Result<u32, DbError> {
        Ok(conn.query_row(
            "SELECT round_model FROM events WHERE id = ?1",
            params![id],
            |row| row.get::<_, i64>(0),
        )? as u32)
    }

    pub fn set_round_model(conn: &Connection, id: &str, model: u32) -> Result<(), DbError> {
        conn.execute(
            "UPDATE events SET round_model = ?2 WHERE id = ?1",
            params![id, model as i64],
        )?;
        Ok(())
    }

    pub fn secret_hex(conn: &Connection, id: &str) -> Result<Option<String>, DbError> {
        Ok(conn
            .query_row(
                "SELECT secret_hex FROM events WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    pub fn set_secret_hex(conn: &Connection, id: &str, secret_hex: &str) -> Result<(), DbError> {
        conn.execute(
            "UPDATE events SET secret_hex = ?2 WHERE id = ?1",
            params![id, secret_hex],
        )?;
        Ok(())
    }

    /// Store the edited name and settings of an event (MSW-202).
    pub fn set_setup(
        conn: &Connection,
        id: &str,
        name: &str,
        settings_json: &str,
        updated_at: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE events SET name = ?2, settings_json = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, name, settings_json, updated_at],
        )? > 0)
    }

    pub fn seed_round_closed_at(conn: &Connection, id: &str) -> Result<Option<i64>, DbError> {
        Ok(conn
            .query_row(
                "SELECT seed_round_closed_at FROM events WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    pub fn set_seed_round_closed_at(
        conn: &Connection,
        id: &str,
        at: Option<i64>,
    ) -> Result<(), DbError> {
        conn.execute(
            "UPDATE events SET seed_round_closed_at = ?2 WHERE id = ?1",
            params![id, at],
        )?;
        Ok(())
    }

    pub fn reveal_at(conn: &Connection, id: &str) -> Result<Option<i64>, DbError> {
        Ok(conn
            .query_row(
                "SELECT reveal_at FROM events WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    pub fn set_reveal_at(conn: &Connection, id: &str, at: Option<i64>) -> Result<(), DbError> {
        conn.execute(
            "UPDATE events SET reveal_at = ?2 WHERE id = ?1",
            params![id, at],
        )?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParticipantRecord {
    pub event_id: String,
    pub user_id: String,
    pub display_name: String,
    pub role: Role,
    pub membership: Membership,
    pub readiness: Readiness,
    pub timezone: String,
    pub max_handoffs: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

struct RawParticipant {
    event_id: String,
    user_id: String,
    display_name: String,
    role: String,
    membership: String,
    readiness: String,
    timezone: String,
    max_handoffs: i64,
    created_at: i64,
    updated_at: i64,
}

impl TryFrom<RawParticipant> for ParticipantRecord {
    type Error = DbError;

    fn try_from(raw: RawParticipant) -> Result<Self, DbError> {
        Ok(Self {
            event_id: raw.event_id,
            user_id: raw.user_id,
            display_name: raw.display_name,
            role: from_db(&raw.role)?,
            membership: from_db(&raw.membership)?,
            readiness: from_db(&raw.readiness)?,
            timezone: raw.timezone,
            max_handoffs: raw.max_handoffs as u32,
            created_at: raw.created_at,
            updated_at: raw.updated_at,
        })
    }
}

fn row_to_raw_participant(row: &Row<'_>) -> rusqlite::Result<RawParticipant> {
    Ok(RawParticipant {
        event_id: row.get(0)?,
        user_id: row.get(1)?,
        display_name: row.get(2)?,
        role: row.get(3)?,
        membership: row.get(4)?,
        readiness: row.get(5)?,
        timezone: row.get(6)?,
        max_handoffs: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

pub struct ParticipantRepo;

impl ParticipantRepo {
    /// Set the Step in opt-in (D-123). Returns false when the person is not
    /// in the event. An upsert keeps the flag.
    pub fn set_step_in(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
        step_in: bool,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE participants SET step_in = ?3 WHERE event_id = ?1 AND user_id = ?2",
            params![event_id, user_id, i64::from(step_in)],
        )?;
        Ok(changed > 0)
    }

    /// True when the person opted in to take extra tracks (D-123).
    pub fn step_in(conn: &Connection, event_id: &str, user_id: &str) -> Result<bool, DbError> {
        Ok(conn
            .query_row(
                "SELECT step_in FROM participants WHERE event_id = ?1 AND user_id = ?2",
                params![event_id, user_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|flag| flag != 0))
    }

    pub fn upsert(conn: &Connection, participant: &ParticipantRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO participants
                (event_id, user_id, display_name, role, membership, readiness,
                 timezone, max_handoffs, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(event_id, user_id) DO UPDATE SET
                display_name = excluded.display_name,
                role = excluded.role,
                membership = excluded.membership,
                readiness = excluded.readiness,
                timezone = excluded.timezone,
                max_handoffs = excluded.max_handoffs,
                updated_at = excluded.updated_at",
            params![
                &participant.event_id,
                &participant.user_id,
                &participant.display_name,
                to_db(&participant.role)?,
                to_db(&participant.membership)?,
                to_db(&participant.readiness)?,
                &participant.timezone,
                participant.max_handoffs as i64,
                participant.created_at,
                participant.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
    ) -> Result<Option<ParticipantRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT event_id, user_id, display_name, role, membership, readiness,
                        timezone, max_handoffs, created_at, updated_at
                 FROM participants WHERE event_id = ?1 AND user_id = ?2",
                params![event_id, user_id],
                row_to_raw_participant,
            )
            .optional()?;
        raw.map(ParticipantRecord::try_from).transpose()
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<ParticipantRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, user_id, display_name, role, membership, readiness,
                    timezone, max_handoffs, created_at, updated_at
             FROM participants WHERE event_id = ?1 ORDER BY user_id",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_raw_participant)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(ParticipantRecord::try_from)
            .collect::<Result<Vec<_>, _>>()
    }

    pub fn delete(conn: &Connection, event_id: &str, user_id: &str) -> Result<bool, DbError> {
        let changed = conn.execute(
            "DELETE FROM participants WHERE event_id = ?1 AND user_id = ?2",
            params![event_id, user_id],
        )?;
        Ok(changed > 0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRecord {
    pub event_id: String,
    pub code: String,
    pub owner_id: String,
    pub state: TrackState,
    pub created_at: i64,
}

struct RawTrack {
    event_id: String,
    code: String,
    owner_id: String,
    state: String,
    created_at: i64,
}

impl TryFrom<RawTrack> for TrackRecord {
    type Error = DbError;

    fn try_from(raw: RawTrack) -> Result<Self, DbError> {
        Ok(Self {
            event_id: raw.event_id,
            code: raw.code,
            owner_id: raw.owner_id,
            state: from_db(&raw.state)?,
            created_at: raw.created_at,
        })
    }
}

fn row_to_raw_track(row: &Row<'_>) -> rusqlite::Result<RawTrack> {
    Ok(RawTrack {
        event_id: row.get(0)?,
        code: row.get(1)?,
        owner_id: row.get(2)?,
        state: row.get(3)?,
        created_at: row.get(4)?,
    })
}

pub struct TrackRepo;

impl TrackRepo {
    pub fn insert(conn: &Connection, track: &TrackRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO tracks (event_id, code, owner_id, state, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                &track.event_id,
                &track.code,
                &track.owner_id,
                to_db(&track.state)?,
                track.created_at
            ],
        )?;
        Ok(())
    }

    pub fn get(
        conn: &Connection,
        event_id: &str,
        code: &str,
    ) -> Result<Option<TrackRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT event_id, code, owner_id, state, created_at
                 FROM tracks WHERE event_id = ?1 AND code = ?2",
                params![event_id, code],
                row_to_raw_track,
            )
            .optional()?;
        raw.map(TrackRecord::try_from).transpose()
    }

    pub fn list_for_event(conn: &Connection, event_id: &str) -> Result<Vec<TrackRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, code, owner_id, state, created_at
             FROM tracks WHERE event_id = ?1 ORDER BY code",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_raw_track)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(TrackRecord::try_from)
            .collect::<Result<Vec<_>, _>>()
    }

    pub fn set_state(
        conn: &Connection,
        event_id: &str,
        code: &str,
        state: TrackState,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE tracks SET state = ?1 WHERE event_id = ?2 AND code = ?3",
            params![to_db(&state)?, event_id, code],
        )?;
        Ok(changed > 0)
    }
}

pub struct SeenRepo;

impl SeenRepo {
    /// Insert a seen pair for one assignment. Returns true when the pair is
    /// new. A retry for the same assignment returns false. A pair that another
    /// assignment already made seen returns `SeenPairRepeat`: that is a
    /// no-repeat violation, never a silent no-op.
    pub fn record(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        participant_id: &str,
        assignment_id: &str,
        reason: &str,
        at: i64,
    ) -> Result<bool, DbError> {
        let existing: Option<Option<String>> = conn
            .query_row(
                "SELECT assignment_id FROM seen_pairs
                 WHERE event_id = ?1 AND track_code = ?2 AND participant_id = ?3",
                params![event_id, track_code, participant_id],
                |row| row.get(0),
            )
            .optional()?;
        match existing {
            Some(Some(owner)) if owner == assignment_id => Ok(false),
            Some(_) => Err(DbError::SeenPairRepeat {
                track: track_code.to_string(),
                participant: participant_id.to_string(),
            }),
            None => {
                conn.execute(
                    "INSERT INTO seen_pairs
                        (event_id, track_code, participant_id, reason, first_seen_at, assignment_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        event_id,
                        track_code,
                        participant_id,
                        reason,
                        at,
                        assignment_id
                    ],
                )?;
                Ok(true)
            }
        }
    }

    pub fn list_for_participant(
        conn: &Connection,
        event_id: &str,
        participant_id: &str,
    ) -> Result<Vec<SeenPairRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT track_code, participant_id, reason, first_seen_at
             FROM seen_pairs WHERE event_id = ?1 AND participant_id = ?2
             ORDER BY first_seen_at, track_code",
        )?;
        let rows = statement
            .query_map(params![event_id, participant_id], |row| {
                Ok(SeenPairRecord {
                    track_code: row.get(0)?,
                    participant_id: row.get(1)?,
                    reason: row.get(2)?,
                    first_seen_at: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn has(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        participant_id: &str,
    ) -> Result<bool, DbError> {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM seen_pairs
             WHERE event_id = ?1 AND track_code = ?2 AND participant_id = ?3",
            params![event_id, track_code, participant_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<SeenPairRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT track_code, participant_id, reason, first_seen_at
             FROM seen_pairs WHERE event_id = ?1 ORDER BY first_seen_at, track_code",
        )?;
        let rows = statement
            .query_map(params![event_id], |row| {
                Ok(SeenPairRecord {
                    track_code: row.get(0)?,
                    participant_id: row.get(1)?,
                    reason: row.get(2)?,
                    first_seen_at: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenPairRecord {
    pub track_code: String,
    pub participant_id: String,
    pub reason: String,
    pub first_seen_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentRecord {
    pub id: String,
    pub event_id: String,
    pub track_code: String,
    pub participant_id: String,
    pub round: u32,
    pub status: AssignmentStatus,
    pub offered_at: i64,
    pub claimed_at: Option<i64>,
    pub due_at: Option<i64>,
    pub submitted_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub extension_secs: i64,
    /// The last instant when the person can claim the offer. It is separate
    /// from the edit due time for a chain or host-list fill-in offer (D-069).
    pub claim_deadline_at: Option<i64>,
    /// The host resolved this turn after its deadline (MSW-201).
    pub late_by_host: bool,
}

struct RawAssignment {
    id: String,
    event_id: String,
    track_code: String,
    participant_id: String,
    round: i64,
    status: String,
    offered_at: i64,
    claimed_at: Option<i64>,
    due_at: Option<i64>,
    submitted_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
    extension_secs: i64,
    claim_deadline_at: Option<i64>,
    late_by_host: i64,
}

impl TryFrom<RawAssignment> for AssignmentRecord {
    type Error = DbError;

    fn try_from(raw: RawAssignment) -> Result<Self, DbError> {
        Ok(Self {
            id: raw.id,
            event_id: raw.event_id,
            track_code: raw.track_code,
            participant_id: raw.participant_id,
            round: raw.round as u32,
            status: from_db(&raw.status)?,
            offered_at: raw.offered_at,
            claimed_at: raw.claimed_at,
            due_at: raw.due_at,
            submitted_at: raw.submitted_at,
            created_at: raw.created_at,
            updated_at: raw.updated_at,
            extension_secs: raw.extension_secs,
            claim_deadline_at: raw.claim_deadline_at,
            late_by_host: raw.late_by_host != 0,
        })
    }
}

fn row_to_raw_assignment(row: &Row<'_>) -> rusqlite::Result<RawAssignment> {
    Ok(RawAssignment {
        id: row.get(0)?,
        event_id: row.get(1)?,
        track_code: row.get(2)?,
        participant_id: row.get(3)?,
        round: row.get(4)?,
        status: row.get(5)?,
        offered_at: row.get(6)?,
        claimed_at: row.get(7)?,
        due_at: row.get(8)?,
        submitted_at: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        extension_secs: row.get(12)?,
        claim_deadline_at: row.get(13)?,
        late_by_host: row.get(14)?,
    })
}

pub struct AssignmentRepo;

impl AssignmentRepo {
    pub fn insert(conn: &Connection, assignment: &AssignmentRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO assignments
                (id, event_id, track_code, participant_id, round, status,
                 offered_at, claimed_at, due_at, submitted_at, created_at, updated_at, extension_secs,
                        claim_deadline_at, late_by_host)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                &assignment.id,
                &assignment.event_id,
                &assignment.track_code,
                &assignment.participant_id,
                assignment.round as i64,
                to_db(&assignment.status)?,
                assignment.offered_at,
                assignment.claimed_at,
                assignment.due_at,
                assignment.submitted_at,
                assignment.created_at,
                assignment.updated_at,
                assignment.extension_secs,
                assignment.claim_deadline_at,
                assignment.late_by_host as i64
            ],
        )?;
        Ok(())
    }

    pub fn get(conn: &Connection, id: &str) -> Result<Option<AssignmentRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT id, event_id, track_code, participant_id, round, status,
                        offered_at, claimed_at, due_at, submitted_at, created_at, updated_at, extension_secs,
                        claim_deadline_at, late_by_host
                 FROM assignments WHERE id = ?1",
                params![id],
                row_to_raw_assignment,
            )
            .optional()?;
        raw.map(AssignmentRecord::try_from).transpose()
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<AssignmentRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, event_id, track_code, participant_id, round, status,
                    offered_at, claimed_at, due_at, submitted_at, created_at, updated_at, extension_secs,
                        claim_deadline_at, late_by_host
             FROM assignments WHERE event_id = ?1 ORDER BY round, track_code",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_raw_assignment)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(AssignmentRecord::try_from)
            .collect::<Result<Vec<_>, _>>()
    }

    pub fn update_status(
        conn: &Connection,
        id: &str,
        status: AssignmentStatus,
        updated_at: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE assignments SET status = ?1, updated_at = ?2 WHERE id = ?3",
            params![to_db(&status)?, updated_at, id],
        )?;
        Ok(changed > 0)
    }

    /// Mark the one claim reminder for this offer (MSW-086). The return value
    /// is true only for the first call.
    pub fn mark_claim_reminder(
        conn: &Connection,
        id: &str,
        reminded_at: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE assignments SET claim_reminded_at = ?1
             WHERE id = ?2 AND claim_reminded_at IS NULL",
            params![reminded_at, id],
        )? > 0)
    }

    pub fn claim_reminder_sent(conn: &Connection, id: &str) -> Result<bool, DbError> {
        Ok(conn
            .query_row(
                "SELECT claim_reminded_at FROM assignments WHERE id = ?1",
                params![id],
                |row| row.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten()
            .is_some())
    }

    pub fn claim(
        conn: &Connection,
        id: &str,
        claimed_at: i64,
        due_at: i64,
        updated_at: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE assignments
             SET status = 'claimed', claimed_at = ?1, due_at = ?2, updated_at = ?3
             WHERE id = ?4 AND status = 'offered'",
            params![claimed_at, due_at, updated_at, id],
        )?;
        Ok(changed > 0)
    }

    pub fn extend(
        conn: &Connection,
        id: &str,
        due_at: i64,
        updated_at: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE assignments
             SET status = 'claimed', due_at = ?1, updated_at = ?2
             WHERE id = ?3 AND status IN ('claimed', 'overdue')",
            params![due_at, updated_at, id],
        )?;
        Ok(changed > 0)
    }

    pub fn set_due(
        conn: &Connection,
        id: &str,
        due_at: i64,
        extension_secs: i64,
        updated_at: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE assignments
             SET due_at = ?1, extension_secs = ?2, updated_at = ?3
             WHERE id = ?4 AND status IN ('offered', 'claimed', 'overdue')",
            params![due_at, extension_secs, updated_at, id],
        )?;
        Ok(changed > 0)
    }

    /// Move a planned assignment to a new round deadline. The claim cutoff and
    /// the edit due time both follow the round. Fill-in assignments use this
    /// only through their own deadline paths.
    pub fn set_due_and_claim(
        conn: &Connection,
        id: &str,
        due_at: i64,
        extension_secs: i64,
        claim_deadline_at: i64,
        updated_at: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE assignments
             SET due_at = ?1, extension_secs = ?2, claim_deadline_at = ?3, updated_at = ?4
             WHERE id = ?5 AND status IN ('offered', 'claimed', 'overdue')",
            params![due_at, extension_secs, claim_deadline_at, updated_at, id],
        )?;
        Ok(changed > 0)
    }

    pub fn revert_overdue(conn: &Connection, id: &str, updated_at: i64) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE assignments SET status = 'claimed', updated_at = ?1
             WHERE id = ?2 AND status = 'overdue'",
            params![updated_at, id],
        )?;
        Ok(changed > 0)
    }

    /// Move every open turn of one event by the pause length (MSW-113). The
    /// due time and the claim cutoff move together. A submitted or expired
    /// turn keeps its times.
    pub fn shift_open_deadlines(
        conn: &Connection,
        event_id: &str,
        delta: i64,
        updated_at: i64,
    ) -> Result<usize, DbError> {
        Ok(conn.execute(
            "UPDATE assignments
             SET due_at = due_at + ?2,
                 claim_deadline_at = claim_deadline_at + ?2,
                 updated_at = ?3
             WHERE event_id = ?1 AND status IN ('offered', 'claimed', 'overdue')
               AND (due_at IS NOT NULL OR claim_deadline_at IS NOT NULL)",
            params![event_id, delta, updated_at],
        )?)
    }

    /// Mark a participant's turn whose file arrived after the deadline
    /// (D-123). The file counts; the host sees the mark.
    pub fn mark_late(conn: &Connection, id: &str) -> Result<(), DbError> {
        conn.execute(
            "UPDATE assignments SET arrived_late = 1 WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    /// The turns of one event whose participant file arrived late (D-123).
    pub fn late_ids(conn: &Connection, event_id: &str) -> Result<Vec<String>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id FROM assignments WHERE event_id = ?1 AND arrived_late = 1 ORDER BY id",
        )?;
        let rows = statement.query_map(params![event_id], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn submit(
        conn: &Connection,
        id: &str,
        submitted_at: i64,
        updated_at: i64,
        late_by_host: bool,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE assignments
             SET status = 'submitted', submitted_at = ?1, updated_at = ?2,
                 late_by_host = MAX(late_by_host, ?4)
             WHERE id = ?3 AND status IN ('claimed', 'overdue', 'submitted')",
            params![submitted_at, updated_at, id, i64::from(late_by_host)],
        )?;
        Ok(changed > 0)
    }

    pub fn latest_for_participant(
        conn: &Connection,
        event_id: &str,
        participant_id: &str,
    ) -> Result<Option<AssignmentRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT id, event_id, track_code, participant_id, round, status,
                        offered_at, claimed_at, due_at, submitted_at, created_at, updated_at, extension_secs,
                        claim_deadline_at, late_by_host
                 FROM assignments
                 WHERE event_id = ?1 AND participant_id = ?2
                 ORDER BY round DESC, created_at DESC LIMIT 1",
                params![event_id, participant_id],
                row_to_raw_assignment,
            )
            .optional()?;
        raw.map(AssignmentRecord::try_from).transpose()
    }

    /// True when a later round or queue wave gave the track to someone, in
    /// any state. The track went on, so the earlier turn is closed.
    pub fn has_later_turn(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        round: u32,
    ) -> Result<bool, DbError> {
        Ok(conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM assignments
                 WHERE event_id = ?1 AND track_code = ?2 AND round > ?3)",
            params![event_id, track_code, round],
            |row| row.get(0),
        )?)
    }

    pub fn list_active(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<AssignmentRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, event_id, track_code, participant_id, round, status,
                    offered_at, claimed_at, due_at, submitted_at, created_at, updated_at, extension_secs,
                        claim_deadline_at, late_by_host
             FROM assignments
             WHERE event_id = ?1 AND status IN ('offered', 'claimed', 'overdue')
             ORDER BY round, track_code",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_raw_assignment)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(AssignmentRecord::try_from)
            .collect::<Result<Vec<_>, _>>()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRecord {
    pub event_id: String,
    pub version: u32,
    pub seed: u64,
    pub rounds: u32,
    pub settings_json: String,
    pub committed_at: i64,
    pub reason: Option<String>,
}

struct RawPlan {
    event_id: String,
    version: i64,
    seed: i64,
    rounds: i64,
    settings_json: String,
    committed_at: i64,
    reason: Option<String>,
}

impl TryFrom<RawPlan> for PlanRecord {
    type Error = DbError;

    fn try_from(raw: RawPlan) -> Result<Self, DbError> {
        Ok(Self {
            event_id: raw.event_id,
            version: raw.version as u32,
            seed: raw.seed as u64,
            rounds: raw.rounds as u32,
            settings_json: raw.settings_json,
            committed_at: raw.committed_at,
            reason: raw.reason,
        })
    }
}

fn row_to_raw_plan(row: &Row<'_>) -> rusqlite::Result<RawPlan> {
    Ok(RawPlan {
        event_id: row.get(0)?,
        version: row.get(1)?,
        seed: row.get(2)?,
        rounds: row.get(3)?,
        settings_json: row.get(4)?,
        committed_at: row.get(5)?,
        reason: row.get(6)?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanAssignmentRecord {
    pub event_id: String,
    pub plan_version: u32,
    pub round: u32,
    pub track_code: String,
    pub participant_id: String,
}

struct RawPlanAssignment {
    event_id: String,
    plan_version: i64,
    round: i64,
    track_code: String,
    participant_id: String,
}

impl TryFrom<RawPlanAssignment> for PlanAssignmentRecord {
    type Error = DbError;

    fn try_from(raw: RawPlanAssignment) -> Result<Self, DbError> {
        Ok(Self {
            event_id: raw.event_id,
            plan_version: raw.plan_version as u32,
            round: raw.round as u32,
            track_code: raw.track_code,
            participant_id: raw.participant_id,
        })
    }
}

fn row_to_raw_plan_assignment(row: &Row<'_>) -> rusqlite::Result<RawPlanAssignment> {
    Ok(RawPlanAssignment {
        event_id: row.get(0)?,
        plan_version: row.get(1)?,
        round: row.get(2)?,
        track_code: row.get(3)?,
        participant_id: row.get(4)?,
    })
}

pub struct PlanRepo;

impl PlanRepo {
    pub fn insert(conn: &Connection, plan: &PlanRecord) -> Result<(), DbError> {
        conn.execute(
            // D-117 removed the schedule commitment. The column stays for
            // old databases and gets an empty value.
            "INSERT INTO plan_versions
                (event_id, version, seed, rounds, settings_json, commitment,
                 committed_at, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, '', ?6, ?7)",
            params![
                &plan.event_id,
                plan.version as i64,
                plan.seed as i64,
                plan.rounds as i64,
                &plan.settings_json,
                plan.committed_at,
                &plan.reason
            ],
        )?;
        Ok(())
    }

    /// The next free plan version, including a voided prior version.
    pub fn next_version(conn: &Connection, event_id: &str) -> Result<u32, DbError> {
        let version: i64 = conn.query_row(
            "SELECT COALESCE(MAX(version), 0) + 1 FROM plan_versions WHERE event_id = ?1",
            params![event_id],
            |row| row.get(0),
        )?;
        Ok(version as u32)
    }

    pub fn latest(conn: &Connection, event_id: &str) -> Result<Option<PlanRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT event_id, version, seed, rounds, settings_json,
                        committed_at, reason
                 FROM plan_versions WHERE event_id = ?1 AND voided_at IS NULL
                 ORDER BY version DESC LIMIT 1",
                params![event_id],
                row_to_raw_plan,
            )
            .optional()?;
        raw.map(PlanRecord::try_from).transpose()
    }

    pub fn void(
        conn: &Connection,
        event_id: &str,
        version: u32,
        now: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE plan_versions SET voided_at = ?3
             WHERE event_id = ?1 AND version = ?2 AND voided_at IS NULL",
            params![event_id, version as i64, now],
        )? > 0)
    }

    pub fn insert_assignment(
        conn: &Connection,
        assignment: &PlanAssignmentRecord,
    ) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO plan_assignments
                (event_id, plan_version, round, track_code, participant_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                &assignment.event_id,
                assignment.plan_version as i64,
                assignment.round as i64,
                &assignment.track_code,
                &assignment.participant_id
            ],
        )?;
        Ok(())
    }

    pub fn list_assignments(
        conn: &Connection,
        event_id: &str,
        plan_version: u32,
    ) -> Result<Vec<PlanAssignmentRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, plan_version, round, track_code, participant_id
             FROM plan_assignments
             WHERE event_id = ?1 AND plan_version = ?2
             ORDER BY round, track_code",
        )?;
        let rows = statement
            .query_map(
                params![event_id, plan_version as i64],
                row_to_raw_plan_assignment,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(PlanAssignmentRecord::try_from)
            .collect::<Result<Vec<_>, _>>()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRecord {
    pub id: String,
    pub event_id: String,
    pub track_code: String,
    pub version: u32,
    pub holder_id: String,
    pub sha256: String,
    pub size: u64,
    pub extension: String,
    pub storage_path: String,
    pub original_sha256: Option<String>,
    pub original_storage_path: Option<String>,
    pub audio_verified: bool,
    pub scrub_summary_json: String,
    pub created_at: i64,
    /// Who added this version: "participant", "host" (MSW-201),
    /// "host_import" (MSW-118), or "rewind" (MSW-111).
    pub source: String,
    /// The earlier version this rewind copied. None for a normal upload.
    pub basis_version: Option<u32>,
    /// True for a version that a rewind replaced. It stays in the chain as
    /// credited extra material (D-053).
    pub extra_material: bool,
}

struct RawFile {
    id: String,
    event_id: String,
    track_code: String,
    version: i64,
    holder_id: String,
    sha256: String,
    size: i64,
    extension: String,
    storage_path: String,
    original_sha256: Option<String>,
    original_storage_path: Option<String>,
    audio_verified: i64,
    scrub_summary_json: String,
    created_at: i64,
    source: String,
    basis_version: Option<i64>,
    extra_material: i64,
}

impl TryFrom<RawFile> for FileRecord {
    type Error = DbError;

    fn try_from(raw: RawFile) -> Result<Self, DbError> {
        Ok(Self {
            id: raw.id,
            event_id: raw.event_id,
            track_code: raw.track_code,
            version: raw.version as u32,
            holder_id: raw.holder_id,
            sha256: raw.sha256,
            size: raw.size as u64,
            extension: raw.extension,
            storage_path: raw.storage_path,
            original_sha256: raw.original_sha256,
            original_storage_path: raw.original_storage_path,
            audio_verified: raw.audio_verified != 0,
            scrub_summary_json: raw.scrub_summary_json,
            created_at: raw.created_at,
            source: raw.source,
            basis_version: raw.basis_version.map(|version| version as u32),
            extra_material: raw.extra_material != 0,
        })
    }
}

fn row_to_raw_file(row: &Row<'_>) -> rusqlite::Result<RawFile> {
    Ok(RawFile {
        id: row.get(0)?,
        event_id: row.get(1)?,
        track_code: row.get(2)?,
        version: row.get(3)?,
        holder_id: row.get(4)?,
        sha256: row.get(5)?,
        size: row.get(6)?,
        extension: row.get(7)?,
        storage_path: row.get(8)?,
        original_sha256: row.get(9)?,
        original_storage_path: row.get(10)?,
        audio_verified: row.get(11)?,
        scrub_summary_json: row.get(12)?,
        created_at: row.get(13)?,
        source: row.get(14)?,
        basis_version: row.get(15)?,
        extra_material: row.get(16)?,
    })
}

pub struct FileRepo;

impl FileRepo {
    /// Replace the v1 seed blob without creating a new version. The host
    /// retains the old blob in the content store.
    pub fn replace_v1(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        file: &FileRecord,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE files
             SET sha256 = ?3, size = ?4, extension = ?5, storage_path = ?6,
                 original_sha256 = ?7, original_storage_path = ?8,
                 audio_verified = ?9, scrub_summary_json = ?10, created_at = ?11
             WHERE event_id = ?1 AND track_code = ?2 AND version = 1",
            params![
                event_id,
                track_code,
                &file.sha256,
                file.size as i64,
                &file.extension,
                &file.storage_path,
                &file.original_sha256,
                &file.original_storage_path,
                i64::from(file.audio_verified),
                &file.scrub_summary_json,
                file.created_at
            ],
        )? > 0)
    }

    pub fn insert(conn: &Connection, file: &FileRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO files
                (id, event_id, track_code, version, holder_id, sha256, size,
                 extension, storage_path, original_sha256, original_storage_path,
                 audio_verified, scrub_summary_json, created_at, source,
                 basis_version, extra_material)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                     ?16, ?17)",
            params![
                &file.id,
                &file.event_id,
                &file.track_code,
                file.version as i64,
                &file.holder_id,
                &file.sha256,
                file.size as i64,
                &file.extension,
                &file.storage_path,
                &file.original_sha256,
                &file.original_storage_path,
                file.audio_verified as i64,
                &file.scrub_summary_json,
                file.created_at,
                &file.source,
                file.basis_version.map(|version| version as i64),
                i64::from(file.extra_material)
            ],
        )?;
        Ok(())
    }

    pub fn get(conn: &Connection, id: &str) -> Result<Option<FileRecord>, DbError> {
        conn.query_row(
            "SELECT id, event_id, track_code, version, holder_id, sha256, size,
                    extension, storage_path, original_sha256, original_storage_path,
                    audio_verified, scrub_summary_json, created_at, source, basis_version, extra_material
             FROM files WHERE id = ?1",
            params![id],
            row_to_raw_file,
        )
        .optional()?
        .map(FileRecord::try_from)
        .transpose()
    }

    /// True when the event has any stored file (MSW-202).
    pub fn any_for_event(conn: &Connection, event_id: &str) -> Result<bool, DbError> {
        Ok(conn
            .query_row(
                "SELECT 1 FROM files WHERE event_id = ?1 LIMIT 1",
                params![event_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Mark the version that a rewind replaced as credited extra material.
    pub fn mark_extra(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        version: u32,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE files SET extra_material = 1
             WHERE event_id = ?1 AND track_code = ?2 AND version = ?3",
            params![event_id, track_code, version as i64],
        )? > 0)
    }

    /// Drop the versions above `version`, which the host chose not to keep
    /// after a restore (MSW-272). The bytes stay in the content store.
    pub fn delete_above(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        version: i64,
    ) -> Result<Vec<String>, DbError> {
        let mut statement = conn.prepare(
            "SELECT sha256 FROM files
             WHERE event_id = ?1 AND track_code = ?2 AND version > ?3 ORDER BY version",
        )?;
        let hashes: Vec<String> = statement
            .query_map(params![event_id, track_code, version], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        conn.execute(
            "DELETE FROM files WHERE event_id = ?1 AND track_code = ?2 AND version > ?3",
            params![event_id, track_code, version],
        )?;
        Ok(hashes)
    }

    pub fn list_for_track(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
    ) -> Result<Vec<FileRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, event_id, track_code, version, holder_id, sha256, size,
                    extension, storage_path, original_sha256, original_storage_path,
                    audio_verified, scrub_summary_json, created_at, source, basis_version, extra_material
             FROM files WHERE event_id = ?1 AND track_code = ?2 ORDER BY version",
        )?;
        let rows = statement
            .query_map(params![event_id, track_code], row_to_raw_file)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(FileRecord::try_from)
            .collect::<Result<Vec<_>, _>>()
    }

    /// The versions that are still in the chain: every version except the
    /// ones an open quarantine hides (MSW-127). The quarantined bytes stay in
    /// the content store and the rows stay in `files`.
    pub fn list_live_for_track(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
    ) -> Result<Vec<FileRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT f.id, f.event_id, f.track_code, f.version, f.holder_id, f.sha256, f.size,
                    f.extension, f.storage_path, f.original_sha256, f.original_storage_path,
                    f.audio_verified, f.scrub_summary_json, f.created_at, f.source,
                    f.basis_version, f.extra_material
             FROM files f
             WHERE f.event_id = ?1 AND f.track_code = ?2
               AND NOT EXISTS (
                   SELECT 1 FROM file_quarantines q
                   WHERE q.event_id = f.event_id
                     AND q.track_code = f.track_code
                     AND q.version = f.version
                     AND q.released_at IS NULL
               )
             ORDER BY f.version",
        )?;
        let rows = statement
            .query_map(params![event_id, track_code], row_to_raw_file)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(FileRecord::try_from)
            .collect::<Result<Vec<_>, _>>()
    }

    /// The version number for the next upload. A quarantined version keeps its
    /// number, so the next upload never collides with it (MSW-127).
    pub fn next_version(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
    ) -> Result<u32, DbError> {
        let highest: Option<i64> = conn.query_row(
            "SELECT MAX(version) FROM files WHERE event_id = ?1 AND track_code = ?2",
            params![event_id, track_code],
            |row| row.get(0),
        )?;
        Ok(highest.map_or(1, |version| version as u32 + 1))
    }

    pub fn list_for_holder(
        conn: &Connection,
        event_id: &str,
        holder_id: &str,
    ) -> Result<Vec<FileRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, event_id, track_code, version, holder_id, sha256, size,
                    extension, storage_path, original_sha256, original_storage_path,
                    audio_verified, scrub_summary_json, created_at, source, basis_version, extra_material
             FROM files WHERE event_id = ?1 AND holder_id = ?2
             ORDER BY track_code, version",
        )?;
        let rows = statement
            .query_map(params![event_id, holder_id], row_to_raw_file)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(FileRecord::try_from)
            .collect::<Result<Vec<_>, _>>()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuarantineRecord {
    pub event_id: String,
    pub track_code: String,
    pub version: u32,
    pub reason: String,
    pub quarantined_at: i64,
    pub released_at: Option<i64>,
}

fn row_to_quarantine(row: &Row<'_>) -> rusqlite::Result<QuarantineRecord> {
    Ok(QuarantineRecord {
        event_id: row.get(0)?,
        track_code: row.get(1)?,
        version: row.get::<_, i64>(2)? as u32,
        reason: row.get(3)?,
        quarantined_at: row.get(4)?,
        released_at: row.get(5)?,
    })
}

pub struct QuarantineRepo;

impl QuarantineRepo {
    /// Hide one version. A version that is already hidden keeps its first row,
    /// so the call reports false and the caller refuses the repeat (MSW-127).
    pub fn quarantine(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        version: u32,
        reason: &str,
        now: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "INSERT INTO file_quarantines
                (event_id, track_code, version, reason, quarantined_at, released_at)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL)
             ON CONFLICT(event_id, track_code, version) DO UPDATE
                SET reason = ?4, quarantined_at = ?5, released_at = NULL
                WHERE file_quarantines.released_at IS NOT NULL",
            params![event_id, track_code, version as i64, reason, now],
        )? > 0)
    }

    /// Put the version back in the chain. The row keeps the history.
    pub fn release(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        version: u32,
        now: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE file_quarantines SET released_at = ?4
             WHERE event_id = ?1 AND track_code = ?2 AND version = ?3
               AND released_at IS NULL",
            params![event_id, track_code, version as i64, now],
        )? > 0)
    }

    pub fn get(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        version: u32,
    ) -> Result<Option<QuarantineRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, track_code, version, reason, quarantined_at, released_at
                 FROM file_quarantines
                 WHERE event_id = ?1 AND track_code = ?2 AND version = ?3",
                params![event_id, track_code, version as i64],
                row_to_quarantine,
            )
            .optional()?)
    }

    /// The versions of one track that are hidden now.
    pub fn list_open(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
    ) -> Result<Vec<QuarantineRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, track_code, version, reason, quarantined_at, released_at
             FROM file_quarantines
             WHERE event_id = ?1 AND track_code = ?2 AND released_at IS NULL
             ORDER BY version",
        )?;
        let rows = statement
            .query_map(params![event_id, track_code], row_to_quarantine)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackTitleRecord {
    pub event_id: String,
    pub track_code: String,
    pub title: String,
    pub set_by: String,
    pub created_at: i64,
}

pub struct TrackTitleRepo;

impl TrackTitleRepo {
    pub fn get(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
    ) -> Result<Option<TrackTitleRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, track_code, title, set_by, created_at
                 FROM track_titles WHERE event_id = ?1 AND track_code = ?2",
                params![event_id, track_code],
                row_to_track_title,
            )
            .optional()?)
    }

    pub fn upsert(conn: &Connection, title: &TrackTitleRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO track_titles (event_id, track_code, title, set_by, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(event_id, track_code) DO UPDATE SET
                title = excluded.title,
                set_by = excluded.set_by,
                created_at = excluded.created_at",
            params![
                &title.event_id,
                &title.track_code,
                &title.title,
                &title.set_by,
                title.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<TrackTitleRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, track_code, title, set_by, created_at
             FROM track_titles WHERE event_id = ?1 ORDER BY track_code",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_track_title)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

fn row_to_track_title(row: &Row<'_>) -> rusqlite::Result<TrackTitleRecord> {
    Ok(TrackTitleRecord {
        event_id: row.get(0)?,
        track_code: row.get(1)?,
        title: row.get(2)?,
        set_by: row.get(3)?,
        created_at: row.get(4)?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackCommentRecord {
    pub id: String,
    pub event_id: String,
    pub track_code: String,
    pub participant_id: String,
    pub kind: String,
    pub body: String,
    pub redacted_at: Option<i64>,
    pub created_at: i64,
}

pub struct TrackCommentRepo;

impl TrackCommentRepo {
    pub fn insert(conn: &Connection, comment: &TrackCommentRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO track_comments
                (id, event_id, track_code, participant_id, kind, body, redacted_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                &comment.id,
                &comment.event_id,
                &comment.track_code,
                &comment.participant_id,
                &comment.kind,
                &comment.body,
                comment.redacted_at,
                comment.created_at
            ],
        )?;
        Ok(())
    }

    pub fn get(conn: &Connection, id: &str) -> Result<Option<TrackCommentRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT id, event_id, track_code, participant_id, kind, body,
                        redacted_at, created_at
                 FROM track_comments WHERE id = ?1",
                params![id],
                row_to_track_comment,
            )
            .optional()?)
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<TrackCommentRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, event_id, track_code, participant_id, kind, body,
                    redacted_at, created_at
             FROM track_comments WHERE event_id = ?1 ORDER BY created_at, id",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_track_comment)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Delete one comment row. A participant note is replaced or cleared
    /// this way (D-117).
    pub fn delete(conn: &Connection, id: &str) -> Result<bool, DbError> {
        Ok(conn.execute("DELETE FROM track_comments WHERE id = ?1", params![id])? > 0)
    }

    pub fn redact(conn: &Connection, id: &str, now: i64) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE track_comments SET redacted_at = ?2
             WHERE id = ?1 AND redacted_at IS NULL",
            params![id, now],
        )? > 0)
    }
}

fn row_to_track_comment(row: &Row<'_>) -> rusqlite::Result<TrackCommentRecord> {
    Ok(TrackCommentRecord {
        id: row.get(0)?,
        event_id: row.get(1)?,
        track_code: row.get(2)?,
        participant_id: row.get(3)?,
        kind: row.get(4)?,
        body: row.get(5)?,
        redacted_at: row.get(6)?,
        created_at: row.get(7)?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecord {
    pub id: i64,
    pub event_id: String,
    pub at: i64,
    pub actor: String,
    pub action: String,
    pub subject: Option<String>,
    pub detail_json: String,
    pub prev_hash: Option<String>,
    pub hash: String,
}

struct RawAudit {
    id: i64,
    event_id: String,
    at: i64,
    actor: String,
    action: String,
    subject: Option<String>,
    detail_json: String,
    prev_hash: Option<String>,
    hash: String,
}

impl TryFrom<RawAudit> for AuditRecord {
    type Error = DbError;

    fn try_from(raw: RawAudit) -> Result<Self, DbError> {
        Ok(Self {
            id: raw.id,
            event_id: raw.event_id,
            at: raw.at,
            actor: raw.actor,
            action: raw.action,
            subject: raw.subject,
            detail_json: raw.detail_json,
            prev_hash: raw.prev_hash,
            hash: raw.hash,
        })
    }
}

fn row_to_raw_audit(row: &Row<'_>) -> rusqlite::Result<RawAudit> {
    Ok(RawAudit {
        id: row.get(0)?,
        event_id: row.get(1)?,
        at: row.get(2)?,
        actor: row.get(3)?,
        action: row.get(4)?,
        subject: row.get(5)?,
        detail_json: row.get(6)?,
        prev_hash: row.get(7)?,
        hash: row.get(8)?,
    })
}

pub struct AuditRepo;

impl AuditRepo {
    /// Append an audit entry and return its hash. The hash covers the previous
    /// hash, so entries cannot be reordered or edited without detection.
    pub fn insert(
        conn: &Connection,
        event_id: &str,
        at: i64,
        actor: &str,
        action: &str,
        subject: Option<&str>,
        detail_json: &str,
    ) -> Result<String, DbError> {
        // MSW-218: every entry records what and why. The text is part of the
        // hash, so the host log and the CSV export can always show it.
        let (subject, detail_json) = crate::audit_text::text(action, subject, detail_json);
        let previous = Self::last_hash(conn, event_id)?;
        let payload = serde_json::json!([
            previous.as_deref().unwrap_or(""),
            event_id,
            at,
            actor,
            action,
            subject.as_deref().unwrap_or(""),
            detail_json
        ])
        .to_string();
        let hash = hex::encode(Sha256::digest(payload.as_bytes()));
        conn.execute(
            "INSERT INTO audit_log
                (event_id, at, actor, action, subject, detail_json, prev_hash, hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                event_id,
                at,
                actor,
                action,
                subject,
                detail_json,
                &previous,
                &hash
            ],
        )?;
        Ok(hash)
    }

    pub fn list_for_event(conn: &Connection, event_id: &str) -> Result<Vec<AuditRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, event_id, at, actor, action, subject, detail_json,
                    prev_hash, hash
             FROM audit_log WHERE event_id = ?1 ORDER BY id DESC",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_raw_audit)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(AuditRecord::try_from).collect()
    }

    /// One page of the log, newest first. `before_id` continues an older
    /// page; the log never materialises in full just to show its top (MSW-261).
    pub fn page(
        conn: &Connection,
        event_id: &str,
        limit: usize,
        before_id: Option<i64>,
    ) -> Result<Vec<AuditRecord>, DbError> {
        let limit = limit.clamp(1, 1000);
        let mut statement = conn.prepare(
            "SELECT id, event_id, at, actor, action, subject, detail_json,
                    prev_hash, hash
             FROM audit_log
             WHERE event_id = ?1 AND (?2 IS NULL OR id < ?2)
             ORDER BY id DESC LIMIT ?3",
        )?;
        let rows = statement
            .query_map(params![event_id, before_id, limit as i64], row_to_raw_audit)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(AuditRecord::try_from).collect()
    }

    /// The number of entries in the event log, so a page can say how much is
    /// older without loading any row.
    pub fn count(conn: &Connection, event_id: &str) -> Result<usize, DbError> {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM audit_log WHERE event_id = ?1",
            params![event_id],
            |row| row.get(0),
        )?;
        Ok(count as usize)
    }

    pub fn last_hash(conn: &Connection, event_id: &str) -> Result<Option<String>, DbError> {
        Ok(conn
            .query_row(
                "SELECT hash FROM audit_log WHERE event_id = ?1 ORDER BY id DESC LIMIT 1",
                params![event_id],
                |row| row.get(0),
            )
            .optional()?)
    }
}

pub struct MetaRepo;

impl MetaRepo {
    pub fn get(conn: &Connection, key: &str) -> Result<Option<String>, DbError> {
        Ok(conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set(conn: &Connection, key: &str, value: &str) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Write a value only when the key is free. False means another writer
    /// won the key, so the caller must treat its action as a no-op.
    pub fn set_if_absent(conn: &Connection, key: &str, value: &str) -> Result<bool, DbError> {
        let changed = conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO NOTHING",
            params![key, value],
        )?;
        Ok(changed > 0)
    }

    pub fn remove(conn: &Connection, key: &str) -> Result<bool, DbError> {
        Ok(conn.execute("DELETE FROM meta WHERE key = ?1", params![key])? > 0)
    }
}

pub struct PrivacyRepo;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IdentityCounts {
    pub tracks: usize,
    pub assignments: usize,
    pub seen_pairs: usize,
    pub files: usize,
    pub plan_assignments: usize,
}

impl PrivacyRepo {
    /// Rewrite every reference to one participant. The caller inserts the
    /// replacement participant first.
    pub fn replace_identity(
        conn: &Connection,
        event_id: &str,
        old_id: &str,
        new_id: &str,
    ) -> Result<IdentityCounts, DbError> {
        let tracks = conn.execute(
            "UPDATE tracks SET owner_id = ?1 WHERE event_id = ?2 AND owner_id = ?3",
            params![new_id, event_id, old_id],
        )?;
        let assignments = conn.execute(
            "UPDATE assignments SET participant_id = ?1
             WHERE event_id = ?2 AND participant_id = ?3",
            params![new_id, event_id, old_id],
        )?;
        let seen_pairs = conn.execute(
            "UPDATE seen_pairs SET participant_id = ?1
             WHERE event_id = ?2 AND participant_id = ?3",
            params![new_id, event_id, old_id],
        )?;
        let files = conn.execute(
            "UPDATE files SET holder_id = ?1 WHERE event_id = ?2 AND holder_id = ?3",
            params![new_id, event_id, old_id],
        )?;
        let plan_assignments = conn.execute(
            "UPDATE plan_assignments SET participant_id = ?1
             WHERE event_id = ?2 AND participant_id = ?3",
            params![new_id, event_id, old_id],
        )?;
        conn.execute(
            "UPDATE track_comments SET participant_id = ?1
             WHERE event_id = ?2 AND participant_id = ?3",
            params![new_id, event_id, old_id],
        )?;
        conn.execute(
            "UPDATE track_titles SET set_by = ?1
             WHERE event_id = ?2 AND set_by = ?3",
            params![new_id, event_id, old_id],
        )?;
        // A restore request is personal data. The deleted person needs none.
        conn.execute(
            "DELETE FROM restore_requests WHERE event_id = ?1 AND user_id = ?2",
            params![event_id, old_id],
        )?;
        // A seed refusal holds a display name and a file name. The host alert
        // goes with the person (MSW-258).
        conn.execute(
            "DELETE FROM seed_refusals WHERE event_id = ?1 AND user_id = ?2",
            params![event_id, old_id],
        )?;
        // An alt-account link names two Discord accounts of one person. The
        // link goes with the person, so the old account id does not stay
        // behind (MSW-116).
        conn.execute(
            "DELETE FROM alt_links
             WHERE event_id = ?1 AND (participant_id = ?2 OR linked_id = ?2)",
            params![event_id, old_id],
        )?;
        // Chain lists hold JSON strings; replace the quoted id exactly.
        let old_json = serde_json::to_string(old_id)?;
        let new_json = serde_json::to_string(new_id)?;
        conn.execute(
            "UPDATE fill_in_chains
             SET host_list_json = REPLACE(host_list_json, ?1, ?2),
                 tried_json = REPLACE(tried_json, ?1, ?2)
             WHERE event_id = ?3",
            params![old_json, new_json, event_id],
        )?;
        Ok(IdentityCounts {
            tracks,
            assignments,
            seen_pairs,
            files,
            plan_assignments,
        })
    }

    /// Remove plan rows after the last opened round. Pass -1 to remove all.
    pub fn delete_plan_after(
        conn: &Connection,
        event_id: &str,
        participant_id: &str,
        round: i64,
    ) -> Result<usize, DbError> {
        let changed = conn.execute(
            "DELETE FROM plan_assignments
             WHERE event_id = ?1 AND participant_id = ?2 AND round > ?3",
            params![event_id, participant_id, round],
        )?;
        Ok(changed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryRecord {
    pub id: String,
    pub event_id: String,
    pub recipient_id: Option<String>,
    pub kind: String,
    pub payload: Vec<u8>,
    pub status: String,
    pub attempts: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub sent_at: Option<i64>,
    pub last_error: Option<String>,
    pub next_attempt_at: i64,
    pub retry_since: Option<i64>,
    pub fallback_thread_id: Option<String>,
}

const DELIVERY_COLUMNS: &str = "id, event_id, recipient_id, kind, payload, status, attempts,
    created_at, updated_at, sent_at, last_error, next_attempt_at, retry_since, fallback_thread_id";

fn row_to_delivery(row: &Row<'_>) -> rusqlite::Result<DeliveryRecord> {
    Ok(DeliveryRecord {
        id: row.get(0)?,
        event_id: row.get(1)?,
        recipient_id: row.get(2)?,
        kind: row.get(3)?,
        payload: row.get(4)?,
        status: row.get(5)?,
        attempts: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        sent_at: row.get(9)?,
        last_error: row.get(10)?,
        next_attempt_at: row.get(11)?,
        retry_since: row.get(12)?,
        fallback_thread_id: row.get(13)?,
    })
}

pub struct DeliveryRepo;

impl DeliveryRepo {
    /// Insert a delivery. The id is the dedupe key. Returns true when the row
    /// is new. A row that failed or was cancelled is re-queued under the same
    /// key, so a failed starter pack or a cancelled static notice can go out
    /// again (D-127). A pending or sent row is unchanged.
    pub fn enqueue(
        conn: &Connection,
        id: &str,
        event_id: &str,
        recipient_id: Option<&str>,
        kind: &str,
        payload: &[u8],
        now: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "INSERT INTO deliveries
                (id, event_id, recipient_id, kind, payload, status, attempts, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'pending', 0, ?6, ?6)
             ON CONFLICT(id) DO UPDATE SET
                 recipient_id = excluded.recipient_id,
                 kind = excluded.kind,
                 payload = excluded.payload,
                 status = 'pending',
                 attempts = 0,
                 updated_at = excluded.updated_at,
                 sent_at = NULL,
                 last_error = NULL,
                 next_attempt_at = excluded.updated_at,
                 retry_since = NULL,
                 fallback_thread_id = NULL
             WHERE deliveries.status IN ('failed', 'cancelled')",
            params![id, event_id, recipient_id, kind, payload, now],
        )?;
        Ok(changed > 0)
    }

    pub fn get(conn: &Connection, id: &str) -> Result<Option<DeliveryRecord>, DbError> {
        let row = conn
            .query_row(
                &format!("SELECT {DELIVERY_COLUMNS} FROM deliveries WHERE id = ?1"),
                params![id],
                row_to_delivery,
            )
            .optional()?;
        Ok(row)
    }

    /// Every pending row, due or not.
    pub fn pending(conn: &Connection, limit: usize) -> Result<Vec<DeliveryRecord>, DbError> {
        Self::due(conn, i64::MAX, limit)
    }

    /// The pending rows whose backoff has ended at `now`. Rows enqueued in
    /// the same second keep their insertion order, so a message ladder stays
    /// in order.
    pub fn due(conn: &Connection, now: i64, limit: usize) -> Result<Vec<DeliveryRecord>, DbError> {
        let mut statement = conn.prepare(&format!(
            "SELECT {DELIVERY_COLUMNS}
             FROM deliveries WHERE status = 'pending' AND next_attempt_at <= ?1
             ORDER BY updated_at, rowid LIMIT ?2"
        ))?;
        let rows = statement
            .query_map(params![now, limit as i64], row_to_delivery)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The unsent rows of one kind, oldest first. The caller filters on the
    /// decoded payload (MSW-127).
    pub fn pending_of_kind(
        conn: &Connection,
        kind: &str,
        limit: usize,
    ) -> Result<Vec<DeliveryRecord>, DbError> {
        let mut statement = conn.prepare(&format!(
            "SELECT {DELIVERY_COLUMNS}
             FROM deliveries WHERE status = 'pending' AND kind = ?1
             ORDER BY updated_at, rowid LIMIT ?2"
        ))?;
        let rows = statement
            .query_map(params![kind, limit as i64], row_to_delivery)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The unsent rows of one kind for one event, oldest first.
    pub fn pending_of_kind_for_event(
        conn: &Connection,
        event_id: &str,
        kind: &str,
        limit: usize,
    ) -> Result<Vec<DeliveryRecord>, DbError> {
        let mut statement = conn.prepare(&format!(
            "SELECT {DELIVERY_COLUMNS}
             FROM deliveries
             WHERE status = 'pending' AND event_id = ?1 AND kind = ?2
             ORDER BY updated_at, rowid LIMIT ?3"
        ))?;
        let rows = statement
            .query_map(params![event_id, kind, limit as i64], row_to_delivery)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_for_recipient(conn: &Connection, recipient_id: &str) -> Result<usize, DbError> {
        Ok(conn.execute(
            "DELETE FROM deliveries WHERE recipient_id = ?1",
            params![recipient_id],
        )?)
    }

    /// Cancel the pending rows of one kind for one person in one event. The
    /// restore answer uses it to drop the invitation without touching an
    /// earlier answer that is still in the outbox (D-127).
    pub fn cancel_pending_of_kind_for_recipient(
        conn: &Connection,
        event_id: &str,
        recipient_id: &str,
        kind: &str,
        now: i64,
        reason: &str,
    ) -> Result<Vec<String>, DbError> {
        let mut statement = conn.prepare(&format!(
            "SELECT {DELIVERY_COLUMNS} FROM deliveries
             WHERE event_id = ?1 AND recipient_id = ?2 AND kind = ?3 AND status = 'pending'"
        ))?;
        let rows = statement
            .query_map(params![event_id, recipient_id, kind], row_to_delivery)?
            .collect::<Result<Vec<_>, _>>()?;
        let mut cancelled = Vec::new();
        for row in rows {
            if Self::cancel(conn, &row.id, now, reason)? {
                cancelled.push(row.id);
            }
        }
        Ok(cancelled)
    }

    pub fn count_pending(conn: &Connection) -> Result<i64, DbError> {
        Ok(conn.query_row(
            "SELECT COUNT(*) FROM deliveries WHERE status = 'pending'",
            [],
            |row| row.get(0),
        )?)
    }

    /// Rewrite the payload of an unsent row and make it due now (MSW-270). A
    /// re-offer carries a new claim deadline, so the DM shows the new time.
    pub fn set_payload(
        conn: &Connection,
        id: &str,
        payload: &[u8],
        now: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE deliveries
             SET payload = ?2, updated_at = ?3, next_attempt_at = ?3
             WHERE id = ?1 AND status = 'pending'",
            params![id, payload, now],
        )?;
        Ok(changed > 0)
    }

    pub fn mark_sent(conn: &Connection, id: &str, now: i64) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE deliveries
             SET status = 'sent', sent_at = ?2, updated_at = ?2, last_error = NULL
             WHERE id = ?1 AND status = 'pending'",
            params![id, now],
        )?;
        Ok(changed > 0)
    }

    /// Count one failed attempt and wait until `next_attempt_at`. The first
    /// retry sets `retry_since`.
    pub fn mark_retry(
        conn: &Connection,
        id: &str,
        now: i64,
        error: &str,
        next_attempt_at: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE deliveries
             SET attempts = attempts + 1, updated_at = ?2, last_error = ?3,
                 next_attempt_at = ?4, retry_since = COALESCE(retry_since, ?2)
             WHERE id = ?1 AND status = 'pending'",
            params![id, now, error, next_attempt_at],
        )?;
        Ok(changed > 0)
    }

    /// The private thread that this participant's earlier fallback used, if
    /// any. It predates the fallback_threads table on an upgraded database.
    pub fn fallback_thread_for(
        conn: &Connection,
        event_id: &str,
        recipient_id: &str,
    ) -> Result<Option<String>, DbError> {
        Ok(conn
            .query_row(
                "SELECT fallback_thread_id FROM deliveries
                 WHERE event_id = ?1 AND recipient_id = ?2
                   AND fallback_thread_id IS NOT NULL AND fallback_thread_id <> ''
                 ORDER BY updated_at DESC, id DESC LIMIT 1",
                params![event_id, recipient_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Keep the private thread of the fallback, so a retry posts there again.
    pub fn set_fallback_thread(
        conn: &Connection,
        id: &str,
        thread_id: &str,
    ) -> Result<(), DbError> {
        conn.execute(
            "UPDATE deliveries SET fallback_thread_id = ?2 WHERE id = ?1",
            params![id, thread_id],
        )?;
        Ok(())
    }

    /// Cancel every unsent row for one recipient in one event. The reason is
    /// kept in `last_error`. Returns the ids of the cancelled rows.
    pub fn cancel_pending_for_recipient(
        conn: &Connection,
        event_id: &str,
        recipient_id: &str,
        now: i64,
        reason: &str,
    ) -> Result<Vec<String>, DbError> {
        let mut statement = conn.prepare(
            "UPDATE deliveries
             SET status = 'cancelled', updated_at = ?3, last_error = ?4
             WHERE event_id = ?1 AND recipient_id = ?2 AND status = 'pending'
             RETURNING id",
        )?;
        let mut ids = statement
            .query_map(params![event_id, recipient_id, now, reason], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        ids.sort();
        Ok(ids)
    }

    /// Cancel every unsent row of one kind for one recipient in one event.
    /// Returns the ids of the cancelled rows.
    pub fn cancel_pending_of_kind(
        conn: &Connection,
        event_id: &str,
        recipient_id: &str,
        kind: &str,
        now: i64,
        reason: &str,
    ) -> Result<Vec<String>, DbError> {
        let mut statement = conn.prepare(
            "UPDATE deliveries
             SET status = 'cancelled', updated_at = ?4, last_error = ?5
             WHERE event_id = ?1 AND recipient_id = ?2 AND kind = ?3 AND status = 'pending'
             RETURNING id",
        )?;
        let mut ids = statement
            .query_map(params![event_id, recipient_id, kind, now, reason], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        ids.sort();
        Ok(ids)
    }

    /// Cancel one unsent row. Returns true when the row was pending.
    pub fn cancel(conn: &Connection, id: &str, now: i64, reason: &str) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE deliveries
             SET status = 'cancelled', updated_at = ?2, last_error = ?3
             WHERE id = ?1 AND status = 'pending'",
            params![id, now, reason],
        )?;
        Ok(changed > 0)
    }

    pub fn mark_failed(
        conn: &Connection,
        id: &str,
        now: i64,
        error: &str,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE deliveries
             SET status = 'failed', updated_at = ?2, last_error = ?3
             WHERE id = ?1 AND status = 'pending'",
            params![id, now, error],
        )?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod delivery_tests {
    use super::*;
    use crate::db::Db;
    use swap_core::EventState;

    fn event() -> EventRecord {
        EventRecord {
            id: "evt-1".to_string(),
            name: "Test Swap".to_string(),
            state: EventState::Draft,
            seed: 42,
            settings_json: "{}".to_string(),
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn enqueue_is_idempotent_and_marks_sent() {
        let db = Db::open_in_memory().unwrap();
        EventRepo::insert(db.conn(), &event()).unwrap();

        assert!(
            DeliveryRepo::enqueue(db.conn(), "key-1", "evt-1", None, "dm", b"payload", 10).unwrap()
        );
        assert!(
            !DeliveryRepo::enqueue(db.conn(), "key-1", "evt-1", None, "dm", b"payload", 11)
                .unwrap()
        );
        assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 1);

        let pending = DeliveryRepo::pending(db.conn(), 10).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, "key-1");
        assert_eq!(pending[0].payload, b"payload");

        assert!(DeliveryRepo::mark_sent(db.conn(), "key-1", 20).unwrap());
        assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 0);
        let sent = DeliveryRepo::get(db.conn(), "key-1").unwrap().unwrap();
        assert_eq!(sent.status, "sent");
        assert_eq!(sent.sent_at, Some(20));
    }

    #[test]
    fn a_rolled_back_enqueue_is_not_visible() {
        let mut db = Db::open_in_memory().unwrap();
        EventRepo::insert(db.conn(), &event()).unwrap();
        {
            let tx = db.conn_mut().transaction().unwrap();
            DeliveryRepo::enqueue(&tx, "rollback", "evt-1", None, "dm", b"payload", 10).unwrap();
            tx.rollback().unwrap();
        }
        assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 0);

        {
            let tx = db.conn_mut().transaction().unwrap();
            DeliveryRepo::enqueue(&tx, "commit", "evt-1", None, "dm", b"payload", 11).unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 1);
    }

    #[test]
    fn a_failed_attempt_stays_pending_until_the_terminal_failure() {
        let db = Db::open_in_memory().unwrap();
        EventRepo::insert(db.conn(), &event()).unwrap();
        DeliveryRepo::enqueue(db.conn(), "key-2", "evt-1", None, "file", b"file", 10).unwrap();

        assert!(DeliveryRepo::mark_retry(db.conn(), "key-2", 20, "temporary", 20).unwrap());
        let row = DeliveryRepo::get(db.conn(), "key-2").unwrap().unwrap();
        assert_eq!(row.status, "pending");
        assert_eq!(row.attempts, 1);
        assert_eq!(row.last_error.as_deref(), Some("temporary"));

        assert!(DeliveryRepo::mark_failed(db.conn(), "key-2", 30, "dm closed").unwrap());
        let row = DeliveryRepo::get(db.conn(), "key-2").unwrap().unwrap();
        assert_eq!(row.status, "failed");
        assert_eq!(row.attempts, 1);
    }

    /// D-051: a leave cancels every unsent delivery to the leaver, and only
    /// in that event.
    #[test]
    fn a_leave_cancels_only_the_pending_rows_of_one_recipient() {
        let db = Db::open_in_memory().unwrap();
        EventRepo::insert(db.conn(), &event()).unwrap();
        let mut other = event();
        other.id = "evt-2".to_string();
        EventRepo::insert(db.conn(), &other).unwrap();
        DeliveryRepo::enqueue(db.conn(), "a", "evt-1", Some("u1"), "dm", b"x", 10).unwrap();
        DeliveryRepo::enqueue(db.conn(), "b", "evt-1", Some("u1"), "offer", b"x", 10).unwrap();
        DeliveryRepo::enqueue(db.conn(), "c", "evt-1", Some("u2"), "dm", b"x", 10).unwrap();
        DeliveryRepo::enqueue(db.conn(), "d", "evt-2", Some("u1"), "dm", b"x", 10).unwrap();
        DeliveryRepo::enqueue(db.conn(), "e", "evt-1", Some("u1"), "dm", b"x", 10).unwrap();
        DeliveryRepo::mark_sent(db.conn(), "e", 11).unwrap();

        let cancelled =
            DeliveryRepo::cancel_pending_for_recipient(db.conn(), "evt-1", "u1", 20, "left")
                .unwrap();
        assert_eq!(cancelled, vec!["a".to_string(), "b".to_string()]);
        let row = DeliveryRepo::get(db.conn(), "a").unwrap().unwrap();
        assert_eq!(row.status, "cancelled");
        assert_eq!(row.last_error.as_deref(), Some("left"));
        assert_eq!(
            DeliveryRepo::get(db.conn(), "c").unwrap().unwrap().status,
            "pending"
        );
        assert_eq!(
            DeliveryRepo::get(db.conn(), "d").unwrap().unwrap().status,
            "pending"
        );
        assert_eq!(
            DeliveryRepo::get(db.conn(), "e").unwrap().unwrap().status,
            "sent"
        );
        assert!(!DeliveryRepo::mark_sent(db.conn(), "a", 30).unwrap());
    }

    #[test]
    fn a_restore_request_is_pending_until_the_answer() {
        let db = Db::open_in_memory().unwrap();
        EventRepo::insert(db.conn(), &event()).unwrap();
        assert!(
            RestoreRepo::pending(db.conn(), "evt-1", "u1")
                .unwrap()
                .is_none()
        );
        RestoreRepo::insert(db.conn(), "evt-1", "u1", 10).unwrap();
        assert!(RestoreRepo::insert(db.conn(), "evt-1", "u1", 11).is_err());
        let pending = RestoreRepo::pending(db.conn(), "evt-1", "u1")
            .unwrap()
            .unwrap();
        assert_eq!(pending.requested_at, 10);
        assert_eq!(pending.status, "pending");
        assert!(RestoreRepo::answer(db.conn(), "evt-1", "u1", "accepted", 20).unwrap());
        assert!(!RestoreRepo::answer(db.conn(), "evt-1", "u1", "declined", 21).unwrap());
        assert!(
            RestoreRepo::pending(db.conn(), "evt-1", "u1")
                .unwrap()
                .is_none()
        );
        RestoreRepo::insert(db.conn(), "evt-1", "u1", 30).unwrap();
        assert_eq!(
            RestoreRepo::list_pending(db.conn(), "evt-1").unwrap().len(),
            1
        );
    }
}

/// A host request to return a person who left (D-051).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreRecord {
    pub event_id: String,
    pub user_id: String,
    pub requested_at: i64,
    pub status: String,
    pub answered_at: Option<i64>,
}

fn row_to_restore(row: &Row<'_>) -> rusqlite::Result<RestoreRecord> {
    Ok(RestoreRecord {
        event_id: row.get(0)?,
        user_id: row.get(1)?,
        requested_at: row.get(2)?,
        status: row.get(3)?,
        answered_at: row.get(4)?,
    })
}

pub struct RestoreRepo;

impl RestoreRepo {
    /// Insert a pending request. A second pending request for the same
    /// person fails on the unique index.
    pub fn insert(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
        now: i64,
    ) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO restore_requests (event_id, user_id, requested_at, status)
             VALUES (?1, ?2, ?3, 'pending')",
            params![event_id, user_id, now],
        )?;
        Ok(())
    }

    pub fn pending(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
    ) -> Result<Option<RestoreRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, user_id, requested_at, status, answered_at
                 FROM restore_requests
                 WHERE event_id = ?1 AND user_id = ?2 AND status = 'pending'",
                params![event_id, user_id],
                row_to_restore,
            )
            .optional()?)
    }

    pub fn list_pending(conn: &Connection, event_id: &str) -> Result<Vec<RestoreRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, user_id, requested_at, status, answered_at
             FROM restore_requests
             WHERE event_id = ?1 AND status = 'pending'
             ORDER BY requested_at, user_id",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_restore)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Close the pending request with `accepted`, `declined`, or `cancelled`.
    /// Returns false when no request was pending.
    pub fn answer(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
        status: &str,
        now: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE restore_requests SET status = ?3, answered_at = ?4
             WHERE event_id = ?1 AND user_id = ?2 AND status = 'pending'",
            params![event_id, user_id, status, now],
        )?;
        Ok(changed > 0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmCursorRecord {
    pub user_id: String,
    pub channel_id: String,
    pub last_seen_message_id: Option<String>,
    pub last_sent_message_id: Option<String>,
    pub updated_at: i64,
}

pub struct DmCursorRepo;

impl DmCursorRepo {
    pub fn upsert(
        conn: &Connection,
        user_id: &str,
        channel_id: &str,
        last_seen_message_id: Option<&str>,
        now: i64,
    ) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO dm_cursors
                (user_id, channel_id, last_seen_message_id, last_sent_message_id, updated_at)
             VALUES (?1, ?2, ?3, NULL, ?4)
             ON CONFLICT(user_id) DO UPDATE SET
                 channel_id = excluded.channel_id,
                 last_seen_message_id = CASE
                     WHEN dm_cursors.last_seen_message_id IS NULL THEN excluded.last_seen_message_id
                     WHEN excluded.last_seen_message_id IS NULL THEN dm_cursors.last_seen_message_id
                     WHEN CAST(excluded.last_seen_message_id AS INTEGER)
                          > CAST(dm_cursors.last_seen_message_id AS INTEGER)
                         THEN excluded.last_seen_message_id
                     ELSE dm_cursors.last_seen_message_id
                 END,
                 updated_at = excluded.updated_at",
            params![user_id, channel_id, last_seen_message_id, now],
        )?;
        Ok(())
    }

    pub fn get(conn: &Connection, user_id: &str) -> Result<Option<DmCursorRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT user_id, channel_id, last_seen_message_id, last_sent_message_id, updated_at
                 FROM dm_cursors WHERE user_id = ?1",
                params![user_id],
                |row| {
                    Ok(DmCursorRecord {
                        user_id: row.get(0)?,
                        channel_id: row.get(1)?,
                        last_seen_message_id: row.get(2)?,
                        last_sent_message_id: row.get(3)?,
                        updated_at: row.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    /// Record an outbound message. An offer also seeds the inbound cursor to
    /// the offer message, so backfill cannot return older history.
    pub fn set_sent(
        conn: &Connection,
        user_id: &str,
        channel_id: &str,
        message_id: &str,
        seed_seen: bool,
        now: i64,
    ) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO dm_cursors
                (user_id, channel_id, last_seen_message_id, last_sent_message_id, updated_at)
             VALUES (?1, ?2, CASE WHEN ?5 THEN ?3 ELSE NULL END, ?3, ?4)
             ON CONFLICT(user_id) DO UPDATE SET
                 channel_id = COALESCE(NULLIF(dm_cursors.channel_id, ''), excluded.channel_id),
                 last_seen_message_id = COALESCE(
                     dm_cursors.last_seen_message_id,
                     excluded.last_seen_message_id
                 ),
                 last_sent_message_id = excluded.last_sent_message_id,
                 updated_at = excluded.updated_at",
            params![user_id, channel_id, message_id, now, seed_seen],
        )?;
        Ok(())
    }

    pub fn delete(conn: &Connection, user_id: &str) -> Result<usize, DbError> {
        Ok(conn.execute(
            "DELETE FROM dm_cursors WHERE user_id = ?1",
            params![user_id],
        )?)
    }

    pub fn list(conn: &Connection) -> Result<Vec<DmCursorRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT user_id, channel_id, last_seen_message_id, last_sent_message_id, updated_at
             FROM dm_cursors ORDER BY user_id",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok(DmCursorRecord {
                    user_id: row.get(0)?,
                    channel_id: row.get(1)?,
                    last_seen_message_id: row.get(2)?,
                    last_sent_message_id: row.get(3)?,
                    updated_at: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

pub struct ProcessedAttachmentRepo;

impl ProcessedAttachmentRepo {
    /// Mark an attachment as processed. Returns true when the row is new.
    pub fn mark(
        conn: &Connection,
        user_id: &str,
        message_id: &str,
        attachment_id: &str,
        now: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "INSERT INTO processed_attachments
                (user_id, message_id, attachment_id, processed_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(user_id, message_id, attachment_id) DO NOTHING",
            params![user_id, message_id, attachment_id, now],
        )?;
        Ok(changed > 0)
    }

    pub fn delete_for_user(conn: &Connection, user_id: &str) -> Result<usize, DbError> {
        Ok(conn.execute(
            "DELETE FROM processed_attachments WHERE user_id = ?1",
            params![user_id],
        )?)
    }

    pub fn is_processed(
        conn: &Connection,
        user_id: &str,
        message_id: &str,
        attachment_id: &str,
    ) -> Result<bool, DbError> {
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM processed_attachments
             WHERE user_id = ?1 AND message_id = ?2 AND attachment_id = ?3",
            params![user_id, message_id, attachment_id],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }
}

#[cfg(test)]
mod dm_cursor_tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn an_offer_seeds_the_inbound_cursor_and_later_sends_do_not() {
        let db = Db::open_in_memory().unwrap();
        DmCursorRepo::set_sent(db.conn(), "u1", "dm", "100", true, 10).unwrap();
        let cursor = DmCursorRepo::get(db.conn(), "u1").unwrap().unwrap();
        assert_eq!(cursor.last_seen_message_id.as_deref(), Some("100"));
        assert_eq!(cursor.last_sent_message_id.as_deref(), Some("100"));

        DmCursorRepo::set_sent(db.conn(), "u1", "dm", "200", false, 20).unwrap();
        let cursor = DmCursorRepo::get(db.conn(), "u1").unwrap().unwrap();
        assert_eq!(cursor.last_seen_message_id.as_deref(), Some("100"));
        assert_eq!(cursor.last_sent_message_id.as_deref(), Some("200"));

        DmCursorRepo::set_sent(db.conn(), "u2", "dm", "300", false, 30).unwrap();
        let cursor = DmCursorRepo::get(db.conn(), "u2").unwrap().unwrap();
        assert!(cursor.last_seen_message_id.is_none());
        assert_eq!(cursor.last_sent_message_id.as_deref(), Some("300"));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssignmentDeadlineRecord {
    pub assignment_id: String,
    pub extension_count: i64,
    pub reminded_50: bool,
    pub reminded_80: bool,
    pub reminded_95: bool,
    pub deadline_reminded: bool,
    pub reminder_deferred: bool,
}

pub struct DeadlineRepo;

impl DeadlineRepo {
    pub fn ensure(conn: &Connection, assignment_id: &str) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO assignment_deadlines (assignment_id)
             VALUES (?1) ON CONFLICT(assignment_id) DO NOTHING",
            params![assignment_id],
        )?;
        Ok(())
    }

    pub fn get(
        conn: &Connection,
        assignment_id: &str,
    ) -> Result<Option<AssignmentDeadlineRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT assignment_id, extension_count, reminded_50, reminded_80,
                        reminded_95, deadline_reminded, reminder_deferred
                 FROM assignment_deadlines WHERE assignment_id = ?1",
                params![assignment_id],
                |row| {
                    Ok(AssignmentDeadlineRecord {
                        assignment_id: row.get(0)?,
                        extension_count: row.get(1)?,
                        reminded_50: row.get::<_, i64>(2)? != 0,
                        reminded_80: row.get::<_, i64>(3)? != 0,
                        reminded_95: row.get::<_, i64>(4)? != 0,
                        deadline_reminded: row.get::<_, i64>(5)? != 0,
                        reminder_deferred: row.get::<_, i64>(6)? != 0,
                    })
                },
            )
            .optional()?)
    }

    pub fn mark_reminder(
        conn: &Connection,
        assignment_id: &str,
        column: &str,
    ) -> Result<bool, DbError> {
        let sql = match column {
            "reminded_50" => {
                "UPDATE assignment_deadlines SET reminded_50 = 1
                 WHERE assignment_id = ?1 AND reminded_50 = 0"
            }
            "reminded_80" => {
                "UPDATE assignment_deadlines SET reminded_80 = 1
                 WHERE assignment_id = ?1 AND reminded_80 = 0"
            }
            "reminded_95" => {
                "UPDATE assignment_deadlines SET reminded_95 = 1
                 WHERE assignment_id = ?1 AND reminded_95 = 0"
            }
            "deadline_reminded" => {
                "UPDATE assignment_deadlines SET deadline_reminded = 1
                 WHERE assignment_id = ?1 AND deadline_reminded = 0"
            }
            _ => {
                return Err(DbError::Sqlite(rusqlite::Error::InvalidParameterName(
                    column.to_string(),
                )));
            }
        };
        Ok(conn.execute(sql, params![assignment_id])? > 0)
    }

    /// True when quiet hours keep a due reminder step for the next awake tick.
    pub fn mark_deferred(conn: &Connection, assignment_id: &str) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE assignment_deadlines SET reminder_deferred = 1
             WHERE assignment_id = ?1 AND reminder_deferred = 0",
            params![assignment_id],
        )? > 0)
    }

    pub fn clear_deferred(conn: &Connection, assignment_id: &str) -> Result<(), DbError> {
        conn.execute(
            "UPDATE assignment_deadlines SET reminder_deferred = 0
             WHERE assignment_id = ?1",
            params![assignment_id],
        )?;
        Ok(())
    }

    pub fn increment_extension(conn: &Connection, assignment_id: &str) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE assignment_deadlines SET extension_count = extension_count + 1
             WHERE assignment_id = ?1",
            params![assignment_id],
        )? > 0)
    }

    pub fn reset_reminders(conn: &Connection, assignment_id: &str) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE assignment_deadlines
             SET reminded_50 = 0, reminded_80 = 0, reminded_95 = 0,
                 deadline_reminded = 0, reminder_deferred = 0,
                 reminder_epoch = reminder_epoch + 1
             WHERE assignment_id = ?1",
            params![assignment_id],
        )? > 0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostDecisionRecord {
    pub id: String,
    pub event_id: String,
    pub assignment_id: Option<String>,
    pub kind: String,
    pub status: String,
    pub requested_hours: Option<i64>,
    pub created_at: i64,
    pub decided_at: Option<i64>,
    pub reason: Option<String>,
}

pub struct HostDecisionRepo;

impl HostDecisionRepo {
    pub fn insert(conn: &Connection, decision: &HostDecisionRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO host_decisions
                (id, event_id, assignment_id, kind, status, requested_hours,
                 created_at, decided_at, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO NOTHING",
            params![
                &decision.id,
                &decision.event_id,
                &decision.assignment_id,
                &decision.kind,
                &decision.status,
                decision.requested_hours,
                decision.created_at,
                decision.decided_at,
                &decision.reason,
            ],
        )?;
        Ok(())
    }

    pub fn get(conn: &Connection, id: &str) -> Result<Option<HostDecisionRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT id, event_id, assignment_id, kind, status, requested_hours,
                        created_at, decided_at, reason
                 FROM host_decisions WHERE id = ?1",
                params![id],
                row_to_host_decision,
            )
            .optional()?)
    }

    /// Make a closed decision open again for a new ask (D-127). The old
    /// decision id stays, so the host card and the answer paths keep their
    /// key. A still-open row is not touched.
    pub fn reopen(
        conn: &Connection,
        id: &str,
        event_id: &str,
        now: i64,
        reason: &str,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE host_decisions
             SET event_id = ?2, status = 'open', created_at = ?3, decided_at = NULL,
                 reason = ?4
             WHERE id = ?1 AND status <> 'open'",
            params![id, event_id, now, reason],
        )? > 0)
    }

    pub fn open_for_assignment(
        conn: &Connection,
        assignment_id: &str,
        kind: &str,
    ) -> Result<Option<HostDecisionRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT id, event_id, assignment_id, kind, status, requested_hours,
                        created_at, decided_at, reason
                 FROM host_decisions
                 WHERE assignment_id = ?1 AND kind = ?2 AND status = 'open'
                 ORDER BY created_at DESC LIMIT 1",
                params![assignment_id, kind],
                row_to_host_decision,
            )
            .optional()?)
    }

    pub fn open_for_key(
        conn: &Connection,
        event_id: &str,
        key: &str,
    ) -> Result<Option<HostDecisionRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT id, event_id, assignment_id, kind, status, requested_hours,
                        created_at, decided_at, reason
                 FROM host_decisions
                 WHERE event_id = ?1 AND (id = ?2 OR assignment_id = ?2) AND status = 'open'
                 ORDER BY created_at DESC LIMIT 1",
                params![event_id, key],
                row_to_host_decision,
            )
            .optional()?)
    }

    pub fn list_open(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<HostDecisionRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, event_id, assignment_id, kind, status, requested_hours,
                    created_at, decided_at, reason
             FROM host_decisions
             WHERE event_id = ?1 AND status = 'open'
             ORDER BY created_at, id",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_host_decision)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn close(
        conn: &Connection,
        id: &str,
        status: &str,
        now: i64,
        reason: &str,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE host_decisions SET status = ?2, decided_at = ?3, reason = ?4
             WHERE id = ?1 AND status = 'open'",
            params![id, status, now, reason],
        )? > 0)
    }
}

/// One co-host invite or role (MSW-117).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoHostRecord {
    pub event_id: String,
    pub user_id: String,
    pub status: String,
    pub invited_at: i64,
    pub expires_at: i64,
    pub accepted_at: Option<i64>,
    pub revoked_at: Option<i64>,
}

pub struct CoHostRepo;

impl CoHostRepo {
    pub fn upsert(conn: &Connection, row: &CoHostRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO co_hosts
                (event_id, user_id, status, invited_at, expires_at, accepted_at, revoked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(event_id, user_id) DO UPDATE SET
                status = excluded.status,
                invited_at = excluded.invited_at,
                expires_at = excluded.expires_at,
                accepted_at = excluded.accepted_at,
                revoked_at = excluded.revoked_at",
            params![
                &row.event_id,
                &row.user_id,
                &row.status,
                row.invited_at,
                row.expires_at,
                row.accepted_at,
                row.revoked_at,
            ],
        )?;
        Ok(())
    }

    pub fn get(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
    ) -> Result<Option<CoHostRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, user_id, status, invited_at, expires_at,
                        accepted_at, revoked_at
                 FROM co_hosts WHERE event_id = ?1 AND user_id = ?2",
                params![event_id, user_id],
                row_to_cohost,
            )
            .optional()?)
    }

    pub fn list_for_event(conn: &Connection, event_id: &str) -> Result<Vec<CoHostRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, user_id, status, invited_at, expires_at,
                    accepted_at, revoked_at
             FROM co_hosts WHERE event_id = ?1 ORDER BY invited_at, user_id",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_cohost)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// True only for a row that is active now. The command calls this inside
    /// its write transaction, so a revoke cannot race an action.
    pub fn is_active(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
        now: i64,
    ) -> Result<bool, DbError> {
        Ok(conn
            .query_row(
                "SELECT 1 FROM co_hosts
                 WHERE event_id = ?1 AND user_id = ?2 AND status = 'active'
                   AND (expires_at > ?3 OR accepted_at IS NOT NULL)",
                params![event_id, user_id, now],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn set_status(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
        status: &str,
        now: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE co_hosts SET
                status = ?3,
                accepted_at = CASE WHEN ?3 = 'active' THEN ?4 ELSE accepted_at END,
                revoked_at = CASE WHEN ?3 = 'revoked' THEN ?4 ELSE revoked_at END
             WHERE event_id = ?1 AND user_id = ?2",
            params![event_id, user_id, status, now],
        )? > 0)
    }

    pub fn active_user_ids(conn: &Connection, event_id: &str) -> Result<Vec<String>, DbError> {
        let mut statement = conn.prepare(
            "SELECT user_id FROM co_hosts
             WHERE event_id = ?1 AND status = 'active' ORDER BY invited_at, user_id",
        )?;
        let rows = statement
            .query_map(params![event_id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The open event that this person runs as a co-host (MSW-266). A co-host
    /// has no participant row, so the participant lookup cannot find it.
    pub fn active_event_for(
        conn: &Connection,
        user_id: &str,
        now: i64,
    ) -> Result<Option<EventRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT e.id, e.name, e.state, e.seed, e.settings_json, e.created_at,
                        e.updated_at
                 FROM events e
                 JOIN co_hosts c ON c.event_id = e.id
                 WHERE c.user_id = ?1 AND c.status = 'active'
                   AND (c.expires_at > ?2 OR c.accepted_at IS NOT NULL)
                   AND e.state IN ('active', 'paused')
                 ORDER BY e.updated_at DESC LIMIT 1",
                params![user_id, now],
                row_to_raw_event,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }
}

fn row_to_cohost(row: &Row<'_>) -> rusqlite::Result<CoHostRecord> {
    Ok(CoHostRecord {
        event_id: row.get(0)?,
        user_id: row.get(1)?,
        status: row.get(2)?,
        invited_at: row.get(3)?,
        expires_at: row.get(4)?,
        accepted_at: row.get(5)?,
        revoked_at: row.get(6)?,
    })
}

/// One decision card for one co-host (MSW-266). The primary key is the
/// decision and the person, so a decision opens one card per co-host and no
/// more. `card_id` is the short token that the buttons carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoHostCardRecord {
    pub event_id: String,
    pub decision_id: String,
    pub user_id: String,
    pub card_id: String,
    pub kind: String,
    pub status: String,
    pub payload_json: String,
    pub created_at: i64,
    pub updated_at: i64,
}

pub struct CoHostCardRepo;

impl CoHostCardRepo {
    /// Insert one card. A repeat of the same decision and person changes
    /// nothing and returns false.
    pub fn insert_if_absent(conn: &Connection, row: &CoHostCardRecord) -> Result<bool, DbError> {
        Ok(conn.execute(
            "INSERT INTO cohost_cards
                (event_id, decision_id, user_id, card_id, kind, status,
                 payload_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT DO NOTHING",
            params![
                &row.event_id,
                &row.decision_id,
                &row.user_id,
                &row.card_id,
                &row.kind,
                &row.status,
                &row.payload_json,
                row.created_at,
                row.updated_at,
            ],
        )? > 0)
    }

    pub fn get(
        conn: &Connection,
        event_id: &str,
        decision_id: &str,
        user_id: &str,
    ) -> Result<Option<CoHostCardRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, decision_id, user_id, card_id, kind, status,
                        payload_json, created_at, updated_at
                 FROM cohost_cards
                 WHERE event_id = ?1 AND decision_id = ?2 AND user_id = ?3",
                params![event_id, decision_id, user_id],
                row_to_cohost_card,
            )
            .optional()?)
    }

    /// Resolve a pressed card by its short id. The event id comes from the
    /// custom id, so a card from another event never resolves.
    pub fn get_by_card(
        conn: &Connection,
        event_id: &str,
        card_id: &str,
    ) -> Result<Option<CoHostCardRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, decision_id, user_id, card_id, kind, status,
                        payload_json, created_at, updated_at
                 FROM cohost_cards
                 WHERE event_id = ?1 AND card_id = ?2",
                params![event_id, card_id],
                row_to_cohost_card,
            )
            .optional()?)
    }

    pub fn set_status(
        conn: &Connection,
        event_id: &str,
        decision_id: &str,
        user_id: &str,
        status: &str,
        now: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE cohost_cards SET status = ?4, updated_at = ?5
             WHERE event_id = ?1 AND decision_id = ?2 AND user_id = ?3",
            params![event_id, decision_id, user_id, status, now],
        )? > 0)
    }

    /// The open cards of one co-host, oldest first.
    pub fn list_open_for(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
    ) -> Result<Vec<CoHostCardRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, decision_id, user_id, card_id, kind, status,
                    payload_json, created_at, updated_at
             FROM cohost_cards
             WHERE event_id = ?1 AND user_id = ?2 AND status = 'open'
             ORDER BY created_at, card_id",
        )?;
        let rows = statement
            .query_map(params![event_id, user_id], row_to_cohost_card)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

fn row_to_cohost_card(row: &Row<'_>) -> rusqlite::Result<CoHostCardRecord> {
    Ok(CoHostCardRecord {
        event_id: row.get(0)?,
        decision_id: row.get(1)?,
        user_id: row.get(2)?,
        card_id: row.get(3)?,
        kind: row.get(4)?,
        status: row.get(5)?,
        payload_json: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    })
}

/// The outage window of a welcome-back card (D-054).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutageHoldRecord {
    pub decision_id: String,
    pub event_id: String,
    pub offline_from: i64,
    pub offline_to: i64,
}

pub struct OutageHoldRepo;

impl OutageHoldRepo {
    pub fn insert(conn: &Connection, hold: &OutageHoldRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO outage_holds (decision_id, event_id, offline_from, offline_to)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(decision_id) DO NOTHING",
            params![
                &hold.decision_id,
                &hold.event_id,
                hold.offline_from,
                hold.offline_to
            ],
        )?;
        Ok(())
    }

    pub fn get(conn: &Connection, decision_id: &str) -> Result<Option<OutageHoldRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT decision_id, event_id, offline_from, offline_to
                 FROM outage_holds WHERE decision_id = ?1",
                params![decision_id],
                row_to_outage_hold,
            )
            .optional()?)
    }

    /// The windows of the open welcome-back cards of an event.
    pub fn list_open(conn: &Connection, event_id: &str) -> Result<Vec<OutageHoldRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT holds.decision_id, holds.event_id, holds.offline_from, holds.offline_to
             FROM outage_holds holds
             JOIN host_decisions decisions ON decisions.id = holds.decision_id
             WHERE holds.event_id = ?1 AND decisions.status = 'open'
             ORDER BY holds.offline_from",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_outage_hold)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

fn row_to_outage_hold(row: &Row<'_>) -> rusqlite::Result<OutageHoldRecord> {
    Ok(OutageHoldRecord {
        decision_id: row.get(0)?,
        event_id: row.get(1)?,
        offline_from: row.get(2)?,
        offline_to: row.get(3)?,
    })
}

/// One person's line on a welcome-back card: the messages that never left the
/// bot during the window (MSW-270).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutageUndeliveredRecord {
    pub decision_id: String,
    pub event_id: String,
    pub user_id: String,
    pub line: String,
}

pub struct OutageUndeliveredRepo;

impl OutageUndeliveredRepo {
    pub fn insert(conn: &Connection, record: &OutageUndeliveredRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO outage_undelivered (decision_id, event_id, user_id, line)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(decision_id, user_id) DO NOTHING",
            params![
                &record.decision_id,
                &record.event_id,
                &record.user_id,
                &record.line
            ],
        )?;
        Ok(())
    }

    /// The lines of one card, in the user order.
    pub fn list(
        conn: &Connection,
        decision_id: &str,
    ) -> Result<Vec<OutageUndeliveredRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT decision_id, event_id, user_id, line
             FROM outage_undelivered WHERE decision_id = ?1 ORDER BY user_id",
        )?;
        let rows = statement
            .query_map(params![decision_id], |row| {
                Ok(OutageUndeliveredRecord {
                    decision_id: row.get(0)?,
                    event_id: row.get(1)?,
                    user_id: row.get(2)?,
                    line: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

/// One refused seed, held as a host alert (MSW-258). The row names the reason
/// and the one action that fixes it. An accepted seed resolves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedRefusalRecord {
    pub event_id: String,
    pub user_id: String,
    /// Empty for a join. The host card never shows it.
    pub track_code: String,
    pub reason_code: String,
    pub display_name: String,
    pub filename: String,
    pub reason: String,
    pub fix: String,
    pub created_at: i64,
}

pub struct SeedRefusalRepo;

impl SeedRefusalRepo {
    /// Record one refusal. Returns true only for a new alert, so a retry of
    /// the same participant, track, and reason adds no card and no audit
    /// entry.
    pub fn record(conn: &Connection, refusal: &SeedRefusalRecord) -> Result<bool, DbError> {
        let changed = conn.execute(
            "INSERT INTO seed_refusals
                (event_id, user_id, track_code, reason_code, display_name, filename,
                 reason, fix, created_at, resolved_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, NULL)
             ON CONFLICT(event_id, user_id, track_code, reason_code) DO UPDATE SET
                display_name = excluded.display_name,
                filename = excluded.filename,
                reason = excluded.reason,
                fix = excluded.fix,
                created_at = excluded.created_at,
                resolved_at = NULL
             WHERE seed_refusals.resolved_at IS NOT NULL",
            params![
                &refusal.event_id,
                &refusal.user_id,
                &refusal.track_code,
                &refusal.reason_code,
                &refusal.display_name,
                &refusal.filename,
                &refusal.reason,
                &refusal.fix,
                refusal.created_at,
            ],
        )?;
        Ok(changed > 0)
    }

    /// The alerts that still wait, newest first.
    pub fn list_open(conn: &Connection, event_id: &str) -> Result<Vec<SeedRefusalRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, user_id, track_code, reason_code, display_name, filename,
                    reason, fix, created_at
             FROM seed_refusals
             WHERE event_id = ?1 AND resolved_at IS NULL
             ORDER BY created_at DESC, reason_code",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_seed_refusal)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// An accepted seed clears every alert for the person.
    pub fn resolve_for_user(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
        now: i64,
    ) -> Result<usize, DbError> {
        Ok(conn.execute(
            "UPDATE seed_refusals SET resolved_at = ?3
             WHERE event_id = ?1 AND user_id = ?2 AND resolved_at IS NULL",
            params![event_id, user_id, now],
        )?)
    }
}

fn row_to_seed_refusal(row: &Row<'_>) -> rusqlite::Result<SeedRefusalRecord> {
    Ok(SeedRefusalRecord {
        event_id: row.get(0)?,
        user_id: row.get(1)?,
        track_code: row.get(2)?,
        reason_code: row.get(3)?,
        display_name: row.get(4)?,
        filename: row.get(5)?,
        reason: row.get(6)?,
        fix: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn row_to_host_decision(row: &Row<'_>) -> rusqlite::Result<HostDecisionRecord> {
    Ok(HostDecisionRecord {
        id: row.get(0)?,
        event_id: row.get(1)?,
        assignment_id: row.get(2)?,
        kind: row.get(3)?,
        status: row.get(4)?,
        requested_hours: row.get(5)?,
        created_at: row.get(6)?,
        decided_at: row.get(7)?,
        reason: row.get(8)?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRoundRecord {
    pub event_id: String,
    pub round_no: u32,
    pub kind: RoundKind,
    pub status: RoundStatus,
    pub opened_at: Option<i64>,
    pub closed_at: Option<i64>,
    pub deadline_at: Option<i64>,
    pub original_deadline_at: Option<i64>,
    pub final_round: bool,
    pub deadline_moves: u32,
}

struct RawEventRound {
    event_id: String,
    round_no: i64,
    kind: String,
    status: String,
    opened_at: Option<i64>,
    closed_at: Option<i64>,
    deadline_at: Option<i64>,
    original_deadline_at: Option<i64>,
    final_round: i64,
    deadline_moves: i64,
}

impl TryFrom<RawEventRound> for EventRoundRecord {
    type Error = DbError;

    fn try_from(raw: RawEventRound) -> Result<Self, DbError> {
        Ok(Self {
            event_id: raw.event_id,
            round_no: raw.round_no as u32,
            kind: from_db(&raw.kind)?,
            status: from_db(&raw.status)?,
            opened_at: raw.opened_at,
            closed_at: raw.closed_at,
            deadline_at: raw.deadline_at,
            original_deadline_at: raw.original_deadline_at,
            final_round: raw.final_round != 0,
            deadline_moves: raw.deadline_moves as u32,
        })
    }
}

fn row_to_raw_event_round(row: &Row<'_>) -> rusqlite::Result<RawEventRound> {
    Ok(RawEventRound {
        event_id: row.get(0)?,
        round_no: row.get(1)?,
        kind: row.get(2)?,
        status: row.get(3)?,
        opened_at: row.get(4)?,
        closed_at: row.get(5)?,
        deadline_at: row.get(6)?,
        original_deadline_at: row.get(7)?,
        final_round: row.get(8)?,
        deadline_moves: row.get(9)?,
    })
}

pub struct RoundRepo;

impl RoundRepo {
    pub fn insert(conn: &Connection, round: &EventRoundRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO event_rounds
                (event_id, round_no, kind, status, opened_at, closed_at, deadline_at,
                 original_deadline_at, final, deadline_moves)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                &round.event_id,
                round.round_no as i64,
                to_db(&round.kind)?,
                to_db(&round.status)?,
                round.opened_at,
                round.closed_at,
                round.deadline_at,
                round.original_deadline_at,
                i64::from(round.final_round),
                round.deadline_moves as i64
            ],
        )?;
        Ok(())
    }

    pub fn get(
        conn: &Connection,
        event_id: &str,
        round_no: u32,
    ) -> Result<Option<EventRoundRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT event_id, round_no, kind, status, opened_at, closed_at,
                        deadline_at, original_deadline_at, final, deadline_moves
                 FROM event_rounds WHERE event_id = ?1 AND round_no = ?2",
                params![event_id, round_no as i64],
                row_to_raw_event_round,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }

    pub fn open_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Option<EventRoundRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT event_id, round_no, kind, status, opened_at, closed_at,
                        deadline_at, original_deadline_at, final, deadline_moves
                 FROM event_rounds WHERE event_id = ?1 AND status = 'open'
                 LIMIT 1",
                params![event_id],
                row_to_raw_event_round,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<EventRoundRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, round_no, kind, status, opened_at, closed_at,
                    deadline_at, original_deadline_at, final, deadline_moves
             FROM event_rounds WHERE event_id = ?1 ORDER BY round_no",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_raw_event_round)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    pub fn set_status(
        conn: &Connection,
        event_id: &str,
        round_no: u32,
        status: RoundStatus,
        now: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE event_rounds SET status = ?3,
                    closed_at = CASE WHEN ?3 = 'closed' THEN ?4 ELSE closed_at END
             WHERE event_id = ?1 AND round_no = ?2",
            params![event_id, round_no as i64, to_db(&status)?, now],
        )? > 0)
    }

    pub fn set_deadline(
        conn: &Connection,
        event_id: &str,
        round_no: u32,
        deadline_at: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE event_rounds
             SET deadline_at = ?3,
                 original_deadline_at = COALESCE(original_deadline_at, deadline_at),
                 deadline_moves = deadline_moves + 1
             WHERE event_id = ?1 AND round_no = ?2 AND status = 'open'",
            params![event_id, round_no as i64, deadline_at],
        )? > 0)
    }

    pub fn close_open_rounds(
        conn: &Connection,
        event_id: &str,
        now: i64,
    ) -> Result<usize, DbError> {
        Ok(conn.execute(
            "UPDATE event_rounds SET status = 'closed', closed_at = ?2
             WHERE event_id = ?1 AND status = 'open'",
            params![event_id, now],
        )?)
    }

    pub fn plan_to_open(
        conn: &Connection,
        event_id: &str,
        round_no: u32,
        now: i64,
        deadline_at: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE event_rounds
             SET status = 'open', opened_at = ?3, deadline_at = ?4,
                 original_deadline_at = COALESCE(original_deadline_at, ?4)
             WHERE event_id = ?1 AND round_no = ?2 AND status = 'planned'",
            params![event_id, round_no as i64, now, deadline_at],
        )? > 0)
    }

    pub fn shift_planned(
        conn: &Connection,
        event_id: &str,
        after_round: u32,
        delta: i64,
    ) -> Result<usize, DbError> {
        Ok(conn.execute(
            "UPDATE event_rounds
             SET deadline_at = deadline_at + ?3,
                 original_deadline_at = original_deadline_at + ?3
             WHERE event_id = ?1 AND round_no > ?2 AND status = 'planned'
               AND deadline_at IS NOT NULL",
            params![event_id, after_round as i64, delta],
        )?)
    }

    /// Move the deadline of the open round by the pause length (MSW-113).
    /// A closed round keeps its deadline, and a planned round is not open.
    pub fn shift_open_deadline(
        conn: &Connection,
        event_id: &str,
        delta: i64,
    ) -> Result<usize, DbError> {
        Ok(conn.execute(
            "UPDATE event_rounds
             SET deadline_at = deadline_at + ?2,
                 original_deadline_at = original_deadline_at + ?2
             WHERE event_id = ?1 AND status = 'open' AND deadline_at IS NOT NULL",
            params![event_id, delta],
        )?)
    }

    /// Move one planned round to a new deadline (MSW-202). A round that is
    /// open or closed keeps its deadline.
    pub fn set_planned_deadline(
        conn: &Connection,
        event_id: &str,
        round_no: u32,
        deadline_at: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE event_rounds
             SET deadline_at = ?3, original_deadline_at = ?3
             WHERE event_id = ?1 AND round_no = ?2 AND status = 'planned'",
            params![event_id, round_no as i64, deadline_at],
        )? > 0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackRecord {
    pub id: String,
    pub event_id: String,
    pub filename: String,
    pub sha256: String,
    pub size: u64,
    pub storage_path: String,
    pub created_at: i64,
    pub locked_at: Option<i64>,
}

pub struct PackRepo;

impl PackRepo {
    pub fn insert(conn: &Connection, pack: &PackRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO packs
                (id, event_id, filename, sha256, size, storage_path, created_at, locked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                &pack.id,
                &pack.event_id,
                &pack.filename,
                &pack.sha256,
                pack.size as i64,
                &pack.storage_path,
                pack.created_at,
                pack.locked_at
            ],
        )?;
        Ok(())
    }

    pub fn get_for_event(conn: &Connection, event_id: &str) -> Result<Option<PackRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT id, event_id, filename, sha256, size, storage_path, created_at, locked_at
                 FROM packs WHERE event_id = ?1",
                params![event_id],
                |row| {
                    Ok(PackRecord {
                        id: row.get(0)?,
                        event_id: row.get(1)?,
                        filename: row.get(2)?,
                        sha256: row.get(3)?,
                        size: row.get::<_, i64>(4)? as u64,
                        storage_path: row.get(5)?,
                        created_at: row.get(6)?,
                        locked_at: row.get(7)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn lock(conn: &Connection, event_id: &str, now: i64) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE packs SET locked_at = ?2 WHERE event_id = ?1 AND locked_at IS NULL",
            params![event_id, now],
        )? > 0)
    }

    pub fn delete_for_event(conn: &Connection, event_id: &str) -> Result<usize, DbError> {
        Ok(conn.execute("DELETE FROM packs WHERE event_id = ?1", params![event_id])?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumArtRecord {
    pub event_id: String,
    pub filename: String,
    pub sha256: String,
    pub size: u64,
    pub storage_path: String,
    pub extension: String,
    pub created_at: i64,
}

pub struct AlbumArtRepo;

impl AlbumArtRepo {
    pub fn set(conn: &Connection, art: &AlbumArtRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO event_album_art
                (event_id, filename, sha256, size, storage_path, extension, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(event_id) DO UPDATE SET
                filename = excluded.filename,
                sha256 = excluded.sha256,
                size = excluded.size,
                storage_path = excluded.storage_path,
                extension = excluded.extension,
                created_at = excluded.created_at",
            params![
                &art.event_id,
                &art.filename,
                &art.sha256,
                art.size as i64,
                &art.storage_path,
                &art.extension,
                art.created_at
            ],
        )?;
        Ok(())
    }

    pub fn get(conn: &Connection, event_id: &str) -> Result<Option<AlbumArtRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, filename, sha256, size, storage_path, extension, created_at
                 FROM event_album_art WHERE event_id = ?1",
                params![event_id],
                |row| {
                    Ok(AlbumArtRecord {
                        event_id: row.get(0)?,
                        filename: row.get(1)?,
                        sha256: row.get(2)?,
                        size: row.get::<_, i64>(3)? as u64,
                        storage_path: row.get(4)?,
                        extension: row.get(5)?,
                        created_at: row.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn delete(conn: &Connection, event_id: &str) -> Result<bool, DbError> {
        Ok(conn.execute(
            "DELETE FROM event_album_art WHERE event_id = ?1",
            params![event_id],
        )? > 0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LateSeedRecord {
    pub id: String,
    pub event_id: String,
    pub user_id: String,
    pub display_name: String,
    pub timezone: String,
    pub max_handoffs: u32,
    pub track_code: String,
    pub filename: String,
    pub sha256: String,
    pub original_sha256: String,
    pub size: u64,
    pub extension: String,
    pub storage_path: String,
    pub original_storage_path: Option<String>,
    pub audio_verified: bool,
    pub scrub_summary_json: String,
    pub status: String,
    pub created_at: i64,
    pub decided_at: Option<i64>,
}

pub struct LateSeedRepo;

impl LateSeedRepo {
    pub fn insert(conn: &Connection, seed: &LateSeedRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO late_seeds
                (id, event_id, user_id, display_name, timezone, max_handoffs, track_code,
                 filename, sha256, original_sha256, size, extension, storage_path,
                 original_storage_path, audio_verified, scrub_summary_json, status,
                 created_at, decided_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                     ?16, ?17, ?18, ?19)
             ON CONFLICT(event_id, user_id) DO UPDATE SET
                 id = excluded.id,
                 display_name = excluded.display_name,
                 timezone = excluded.timezone,
                 max_handoffs = excluded.max_handoffs,
                 track_code = excluded.track_code,
                 filename = excluded.filename,
                 sha256 = excluded.sha256,
                 original_sha256 = excluded.original_sha256,
                 size = excluded.size,
                 extension = excluded.extension,
                 storage_path = excluded.storage_path,
                 original_storage_path = excluded.original_storage_path,
                 audio_verified = excluded.audio_verified,
                 scrub_summary_json = excluded.scrub_summary_json,
                 status = 'pending',
                 created_at = excluded.created_at,
                 decided_at = NULL",
            params![
                &seed.id,
                &seed.event_id,
                &seed.user_id,
                &seed.display_name,
                &seed.timezone,
                seed.max_handoffs as i64,
                &seed.track_code,
                &seed.filename,
                &seed.sha256,
                &seed.original_sha256,
                seed.size as i64,
                &seed.extension,
                &seed.storage_path,
                &seed.original_storage_path,
                i64::from(seed.audio_verified),
                &seed.scrub_summary_json,
                &seed.status,
                seed.created_at,
                seed.decided_at
            ],
        )?;
        Ok(())
    }

    pub fn get(
        conn: &Connection,
        event_id: &str,
        id: &str,
    ) -> Result<Option<LateSeedRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT id, event_id, user_id, display_name, timezone, max_handoffs, track_code,
                        filename, sha256, original_sha256, size, extension, storage_path,
                        original_storage_path, audio_verified, scrub_summary_json, status,
                        created_at, decided_at
                 FROM late_seeds WHERE event_id = ?1 AND id = ?2",
                params![event_id, id],
                row_to_late_seed,
            )
            .optional()?)
    }

    /// The held seed of one person, across events. A late seed has no
    /// participant row, so `/swap status` cannot find the event another way.
    pub fn pending_for_user(
        conn: &Connection,
        user_id: &str,
    ) -> Result<Option<LateSeedRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT id, event_id, user_id, display_name, timezone, max_handoffs, track_code,
                        filename, sha256, original_sha256, size, extension, storage_path,
                        original_storage_path, audio_verified, scrub_summary_json, status,
                        created_at, decided_at
                 FROM late_seeds WHERE user_id = ?1 AND status = 'pending'
                 ORDER BY created_at DESC, id DESC LIMIT 1",
                params![user_id],
                row_to_late_seed,
            )
            .optional()?)
    }

    pub fn list_pending(conn: &Connection, event_id: &str) -> Result<Vec<LateSeedRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, event_id, user_id, display_name, timezone, max_handoffs, track_code,
                    filename, sha256, original_sha256, size, extension, storage_path,
                    original_storage_path, audio_verified, scrub_summary_json, status,
                    created_at, decided_at
             FROM late_seeds WHERE event_id = ?1 AND status = 'pending'
             ORDER BY created_at, id",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_late_seed)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_status(
        conn: &Connection,
        event_id: &str,
        id: &str,
        status: &str,
        now: i64,
    ) -> Result<bool, DbError> {
        Ok(conn.execute(
            "UPDATE late_seeds SET status = ?3, decided_at = ?4
             WHERE event_id = ?1 AND id = ?2 AND status = 'pending'",
            params![event_id, id, status, now],
        )? > 0)
    }
}

fn row_to_late_seed(row: &Row<'_>) -> rusqlite::Result<LateSeedRecord> {
    Ok(LateSeedRecord {
        id: row.get(0)?,
        event_id: row.get(1)?,
        user_id: row.get(2)?,
        display_name: row.get(3)?,
        timezone: row.get(4)?,
        max_handoffs: row.get::<_, i64>(5)? as u32,
        track_code: row.get(6)?,
        filename: row.get(7)?,
        sha256: row.get(8)?,
        original_sha256: row.get(9)?,
        size: row.get::<_, i64>(10)? as u64,
        extension: row.get(11)?,
        storage_path: row.get(12)?,
        original_storage_path: row.get(13)?,
        audio_verified: row.get::<_, i64>(14)? != 0,
        scrub_summary_json: row.get(15)?,
        status: row.get(16)?,
        created_at: row.get(17)?,
        decided_at: row.get(18)?,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailabilityRecord {
    pub id: String,
    pub event_id: String,
    pub participant_id: String,
    pub starts_at: i64,
    pub ends_at: i64,
    pub kind: String,
    pub note: Option<String>,
    pub created_at: i64,
}

pub struct AvailabilityRepo;

impl AvailabilityRepo {
    pub fn insert(conn: &Connection, range: &AvailabilityRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO participant_availability
                (id, event_id, participant_id, starts_at, ends_at, kind, note, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                &range.id,
                &range.event_id,
                &range.participant_id,
                range.starts_at,
                range.ends_at,
                &range.kind,
                &range.note,
                range.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<AvailabilityRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT id, event_id, participant_id, starts_at, ends_at, kind, note, created_at
             FROM participant_availability WHERE event_id = ?1
             ORDER BY starts_at, id",
        )?;
        let rows = statement
            .query_map(params![event_id], |row| {
                Ok(AvailabilityRecord {
                    id: row.get(0)?,
                    event_id: row.get(1)?,
                    participant_id: row.get(2)?,
                    starts_at: row.get(3)?,
                    ends_at: row.get(4)?,
                    kind: row.get(5)?,
                    note: row.get(6)?,
                    created_at: row.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete(conn: &Connection, event_id: &str, id: &str) -> Result<bool, DbError> {
        Ok(conn.execute(
            "DELETE FROM participant_availability WHERE event_id = ?1 AND id = ?2",
            params![event_id, id],
        )? > 0)
    }
}

/// One fill-in chain for a stranded classic slot. `tried` lists every person
/// who received an offer or was skipped as ineligible, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillInChainRecord {
    pub id: String,
    pub event_id: String,
    pub track_code: String,
    pub round: u32,
    pub flow: String,
    pub host_list: Vec<String>,
    pub tried: Vec<String>,
    pub offers: u32,
    pub current_assignment_id: Option<String>,
    pub status: String,
    pub created_at: i64,
    pub updated_at: i64,
}

pub struct FillInChainRepo;

const CHAIN_COLUMNS: &str = "id, event_id, track_code, round, flow, host_list_json, tried_json,
    offers, current_assignment_id, status, created_at, updated_at";

fn row_to_chain(row: &Row<'_>) -> rusqlite::Result<(FillInChainRecord, String, String)> {
    Ok((
        FillInChainRecord {
            id: row.get(0)?,
            event_id: row.get(1)?,
            track_code: row.get(2)?,
            round: row.get(3)?,
            flow: row.get(4)?,
            host_list: Vec::new(),
            tried: Vec::new(),
            offers: row.get(7)?,
            current_assignment_id: row.get(8)?,
            status: row.get(9)?,
            created_at: row.get(10)?,
            updated_at: row.get(11)?,
        },
        row.get(5)?,
        row.get(6)?,
    ))
}

fn decode_chain(raw: (FillInChainRecord, String, String)) -> Result<FillInChainRecord, DbError> {
    let (mut chain, host_list, tried) = raw;
    chain.host_list = serde_json::from_str(&host_list)?;
    chain.tried = serde_json::from_str(&tried)?;
    Ok(chain)
}

impl FillInChainRepo {
    /// Insert or replace the whole chain row.
    pub fn save(conn: &Connection, chain: &FillInChainRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO fill_in_chains
                (id, event_id, track_code, round, flow, host_list_json, tried_json, offers,
                 current_assignment_id, status, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                host_list_json = excluded.host_list_json,
                tried_json = excluded.tried_json,
                offers = excluded.offers,
                current_assignment_id = excluded.current_assignment_id,
                status = excluded.status,
                updated_at = excluded.updated_at",
            params![
                &chain.id,
                &chain.event_id,
                &chain.track_code,
                chain.round,
                &chain.flow,
                serde_json::to_string(&chain.host_list)?,
                serde_json::to_string(&chain.tried)?,
                chain.offers,
                &chain.current_assignment_id,
                &chain.status,
                chain.created_at,
                chain.updated_at,
            ],
        )?;
        Ok(())
    }

    fn query(
        conn: &Connection,
        filter: &str,
        values: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<FillInChainRecord>, DbError> {
        let mut statement = conn.prepare(&format!(
            "SELECT {CHAIN_COLUMNS} FROM fill_in_chains WHERE {filter} ORDER BY created_at, id"
        ))?;
        let rows = statement
            .query_map(values, row_to_chain)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter().map(decode_chain).collect()
    }

    pub fn list_active(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<FillInChainRecord>, DbError> {
        Self::query(conn, "event_id = ?1 AND status = 'active'", &[&event_id])
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<FillInChainRecord>, DbError> {
        Self::query(conn, "event_id = ?1", &[&event_id])
    }

    pub fn active_for_assignment(
        conn: &Connection,
        assignment_id: &str,
    ) -> Result<Option<FillInChainRecord>, DbError> {
        Ok(Self::query(
            conn,
            "current_assignment_id = ?1 AND status = 'active'",
            &[&assignment_id],
        )?
        .into_iter()
        .next())
    }

    pub fn active_for_slot(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        round: u32,
    ) -> Result<Option<FillInChainRecord>, DbError> {
        Ok(Self::query(
            conn,
            "event_id = ?1 AND track_code = ?2 AND round = ?3 AND status = 'active'",
            &[&event_id, &track_code, &round],
        )?
        .into_iter()
        .next())
    }
}

/// The expiry count of one participant in one event (MSW-084, D-117). A
/// missing row means no expired offer. The count only orders the fill-in
/// list: it never blocks or pauses the person. The table keeps its old
/// column name, `strikes`, and the unused cooldown and pause columns.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpiryStateRecord {
    pub event_id: String,
    pub participant_id: String,
    pub expiries: u32,
    pub updated_at: i64,
}

pub struct ExpiryStateRepo;

fn row_to_expiry_state(row: &Row<'_>) -> rusqlite::Result<ExpiryStateRecord> {
    Ok(ExpiryStateRecord {
        event_id: row.get(0)?,
        participant_id: row.get(1)?,
        expiries: row.get::<_, i64>(2)? as u32,
        updated_at: row.get(3)?,
    })
}

impl ExpiryStateRepo {
    pub fn get(
        conn: &Connection,
        event_id: &str,
        participant_id: &str,
    ) -> Result<Option<ExpiryStateRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, participant_id, strikes, updated_at
                 FROM participant_expiry_state
                 WHERE event_id = ?1 AND participant_id = ?2",
                params![event_id, participant_id],
                row_to_expiry_state,
            )
            .optional()?)
    }

    pub fn upsert(conn: &Connection, state: &ExpiryStateRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO participant_expiry_state
                (event_id, participant_id, strikes, cooldown_until, paused_at, updated_at)
             VALUES (?1, ?2, ?3, NULL, NULL, ?4)
             ON CONFLICT(event_id, participant_id) DO UPDATE SET
                strikes = excluded.strikes,
                cooldown_until = NULL,
                paused_at = NULL,
                updated_at = excluded.updated_at",
            params![
                &state.event_id,
                &state.participant_id,
                state.expiries as i64,
                state.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<ExpiryStateRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, participant_id, strikes, updated_at
             FROM participant_expiry_state
             WHERE event_id = ?1
             ORDER BY participant_id",
        )?;
        let rows = statement
            .query_map(params![event_id], row_to_expiry_state)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

/// One `(track, participant)` pair whose offer expired (MSW-085). The pair is
/// not seen. D-118: the queue offers the pair again only as a last resort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiredPairRecord {
    pub event_id: String,
    pub track_code: String,
    pub participant_id: String,
    pub expiries: u32,
    pub last_expired_at: i64,
    pub last_assignment_id: Option<String>,
}

pub struct ExpiredPairRepo;

impl ExpiredPairRepo {
    /// Record one expiry. A second expiry of the same pair increments the
    /// count and keeps the latest facts.
    pub fn record(conn: &Connection, pair: &ExpiredPairRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO expired_pairs
                (event_id, track_code, participant_id, expiries, last_expired_at,
                 cooldown_until, last_assignment_id)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6)
             ON CONFLICT(event_id, track_code, participant_id) DO UPDATE SET
                expiries = expired_pairs.expiries + 1,
                last_expired_at = excluded.last_expired_at,
                cooldown_until = NULL,
                last_assignment_id = excluded.last_assignment_id",
            params![
                &pair.event_id,
                &pair.track_code,
                &pair.participant_id,
                pair.expiries as i64,
                pair.last_expired_at,
                &pair.last_assignment_id
            ],
        )?;
        Ok(())
    }

    pub fn get(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        participant_id: &str,
    ) -> Result<Option<ExpiredPairRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, track_code, participant_id, expiries, last_expired_at,
                        last_assignment_id
                 FROM expired_pairs
                 WHERE event_id = ?1 AND track_code = ?2 AND participant_id = ?3",
                params![event_id, track_code, participant_id],
                row_to_expired_pair,
            )
            .optional()?)
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<ExpiredPairRecord>, DbError> {
        Self::query(conn, event_id, None)
    }

    pub fn list_for_participant(
        conn: &Connection,
        event_id: &str,
        participant_id: &str,
    ) -> Result<Vec<ExpiredPairRecord>, DbError> {
        Self::query(conn, event_id, Some(participant_id))
    }

    fn query(
        conn: &Connection,
        event_id: &str,
        participant_id: Option<&str>,
    ) -> Result<Vec<ExpiredPairRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, track_code, participant_id, expiries, last_expired_at,
                    last_assignment_id
             FROM expired_pairs
             WHERE event_id = ?1 AND (?2 IS NULL OR participant_id = ?2)
             ORDER BY participant_id, track_code",
        )?;
        let rows = statement
            .query_map(params![event_id, participant_id], row_to_expired_pair)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

fn row_to_expired_pair(row: &Row<'_>) -> rusqlite::Result<ExpiredPairRecord> {
    Ok(ExpiredPairRecord {
        event_id: row.get(0)?,
        track_code: row.get(1)?,
        participant_id: row.get(2)?,
        expiries: row.get::<_, i64>(3)? as u32,
        last_expired_at: row.get(4)?,
        last_assignment_id: row.get(5)?,
    })
}

/// The measured facts of one delivered file (D-102, MSW-292). The key is the
/// content hash, because the facts are a property of the bytes. These rows are
/// host-only. A column that the format or the sidecar cannot supply stays
/// NULL, so a surface never reads a guessed number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionFactsRecord {
    pub event_id: String,
    /// The SHA-256 of the delivered bytes: `files.sha256`.
    pub sha256: String,
    pub duration_ms: Option<u64>,
    pub size: Option<u64>,
    pub patterns: Option<u32>,
    pub orders: Option<u32>,
    pub channels: Option<u32>,
    pub instruments: Option<u32>,
    pub samples: Option<u32>,
    /// A JSON array of the samples (name and audio hash), or `None` when the
    /// format or the read gave no sample list.
    pub samples_json: Option<String>,
    /// A JSON array of the instrument names, with the same `None` rule.
    pub instruments_json: Option<String>,
    pub created_at: i64,
}

pub struct VersionFactsRepo;

const VERSION_FACTS_COLUMNS: &str = "event_id, sha256, duration_ms, size, patterns, orders,
     channels, instruments, samples, samples_json, instruments_json, created_at";

impl VersionFactsRepo {
    /// Store the facts of one delivered file. The same bytes measure the same,
    /// so a second insert keeps the first row.
    pub fn insert(conn: &Connection, facts: &VersionFactsRecord) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO version_facts (event_id, sha256, duration_ms, size, patterns, orders,
                 channels, instruments, samples, samples_json, instruments_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(event_id, sha256) DO NOTHING",
            params![
                &facts.event_id,
                &facts.sha256,
                facts.duration_ms.map(|value| value as i64),
                facts.size.map(|value| value as i64),
                facts.patterns.map(i64::from),
                facts.orders.map(i64::from),
                facts.channels.map(i64::from),
                facts.instruments.map(i64::from),
                facts.samples.map(i64::from),
                &facts.samples_json,
                &facts.instruments_json,
                facts.created_at,
            ],
        )?;
        Ok(())
    }

    /// Every row of one event. The read behind every change summary.
    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<VersionFactsRecord>, DbError> {
        let mut statement = conn.prepare(&format!(
            "SELECT {VERSION_FACTS_COLUMNS} FROM version_facts WHERE event_id = ?1 ORDER BY sha256"
        ))?;
        let rows = statement
            .query_map(params![event_id], row_to_version_facts)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

fn row_to_version_facts(row: &Row<'_>) -> rusqlite::Result<VersionFactsRecord> {
    // A negative or an oversize number cannot come from this app. It reads as
    // "not measured", never as a wrong number.
    let large = |index: usize| -> rusqlite::Result<Option<u64>> {
        Ok(row
            .get::<_, Option<i64>>(index)?
            .and_then(|value| u64::try_from(value).ok()))
    };
    let count = |index: usize| -> rusqlite::Result<Option<u32>> {
        Ok(row
            .get::<_, Option<i64>>(index)?
            .and_then(|value| u32::try_from(value).ok()))
    };
    Ok(VersionFactsRecord {
        event_id: row.get(0)?,
        sha256: row.get(1)?,
        duration_ms: large(2)?,
        size: large(3)?,
        patterns: count(4)?,
        orders: count(5)?,
        channels: count(6)?,
        instruments: count(7)?,
        samples: count(8)?,
        samples_json: row.get(9)?,
        instruments_json: row.get(10)?,
        created_at: row.get(11)?,
    })
}

/// One durable private thread for a participant whose DMs are closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackThreadRecord {
    pub event_id: String,
    pub user_id: String,
    pub thread_id: String,
    pub created_at: i64,
}

pub struct FallbackThreadRepo;

impl FallbackThreadRepo {
    pub fn get(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
    ) -> Result<Option<FallbackThreadRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, user_id, thread_id, created_at
                 FROM fallback_threads WHERE event_id = ?1 AND user_id = ?2",
                params![event_id, user_id],
                |row| {
                    Ok(FallbackThreadRecord {
                        event_id: row.get(0)?,
                        user_id: row.get(1)?,
                        thread_id: row.get(2)?,
                        created_at: row.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn insert(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
        thread_id: &str,
        now: i64,
    ) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO fallback_threads (event_id, user_id, thread_id, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(event_id, user_id) DO UPDATE SET thread_id = excluded.thread_id",
            params![event_id, user_id, thread_id, now],
        )?;
        Ok(())
    }

    /// The participant behind a private fallback thread, for an inbound file.
    pub fn participant_for_thread(
        conn: &Connection,
        thread_id: &str,
    ) -> Result<Option<(String, String)>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, user_id FROM fallback_threads WHERE thread_id = ?1",
                params![thread_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    /// True when this participant has a private thread because a DM bounced.
    pub fn exists(conn: &Connection, event_id: &str, user_id: &str) -> Result<bool, DbError> {
        Ok(conn
            .query_row(
                "SELECT 1 FROM fallback_threads WHERE event_id = ?1 AND user_id = ?2",
                params![event_id, user_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Remove the stored thread for one person. Returns the thread id so the
    /// caller can remove its hint meta rows (D-127).
    pub fn delete_for_event_user(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
    ) -> Result<Option<String>, DbError> {
        let thread_id = Self::get(conn, event_id, user_id)?.map(|record| record.thread_id);
        conn.execute(
            "DELETE FROM fallback_threads WHERE event_id = ?1 AND user_id = ?2",
            params![event_id, user_id],
        )?;
        Ok(thread_id)
    }

    /// Every fallback thread in an event that can still run. The startup
    /// backfill reads these even when the person has no DM cursor, because a
    /// closed join DM never created one.
    pub fn list_open(conn: &Connection) -> Result<Vec<FallbackThreadRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT f.event_id, f.user_id, f.thread_id, f.created_at
             FROM fallback_threads f
             JOIN events e ON e.id = f.event_id
             WHERE e.state NOT IN ('reveal', 'archived')
             ORDER BY f.created_at, f.user_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(FallbackThreadRecord {
                event_id: row.get(0)?,
                user_id: row.get(1)?,
                thread_id: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<FallbackThreadRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, user_id, thread_id, created_at
             FROM fallback_threads WHERE event_id = ?1 ORDER BY created_at, user_id",
        )?;
        let rows = statement
            .query_map(params![event_id], |row| {
                Ok(FallbackThreadRecord {
                    event_id: row.get(0)?,
                    user_id: row.get(1)?,
                    thread_id: row.get(2)?,
                    created_at: row.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}
