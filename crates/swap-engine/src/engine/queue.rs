//! Queue mode: readiness, coverage, release times, and offer waves.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Duration as ChronoDuration, NaiveDate, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use swap_core::{
    AssignmentStatus, EventState, Membership, ParticipantId, QueueCandidate, Readiness, Role,
    TrackCode, TrackState, choose_queue_offers,
};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Connection, Db, DbError, EventRepo,
    ExpiredPairRecord, ExpiredPairRepo, LinkRepo, MetaRepo, ParticipantRecord, ParticipantRepo,
    SeenRepo, TrackRecord, TrackRepo, Transaction, TransactionBehavior,
};

use super::{
    EngineError, begin, commit, insert_offer, load_event, move_track, parse_settings,
    pause_release_key, require_open_event, require_state,
};
use crate::delivery::enqueue_effect;
use crate::effects::Effect;
use crate::ids::assignment_id;
use crate::settings::{EventSettings, Mode};
use crate::status_post;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueueWaveOutcome {
    pub offers: usize,
    pub effects: Vec<Effect>,
    /// Ready people that the wave passed over, with the reason.
    pub skips: Vec<QueueSkip>,
}

/// One ready participant that the queue did not offer a track this wave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueSkip {
    pub participant_id: String,
    pub reason: String,
}

pub(super) fn queue_release_stop_key(event_id: &str) -> String {
    format!("async-stop:{event_id}")
}

fn queue_stopped(conn: &Connection, event_id: &str) -> Result<bool, EngineError> {
    Ok(MetaRepo::get(conn, &queue_release_stop_key(event_id))?.is_some())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueGap {
    pub track_code: String,
    pub participant_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueCoverage {
    pub tracks: usize,
    pub participants: usize,
    pub exposed_pairs: usize,
    pub possible_pairs: usize,
    /// Pairs with an offer that is still open. Exposed, offered, and gaps
    /// cover every possible pair, so a screen can add them up.
    pub offered_pairs: usize,
    pub claimed_handoffs: usize,
    pub target_handoffs: usize,
    /// Seen pairs whose turn ended without a submitted edit: a claimed
    /// deadline miss, a claim-then-skip, or a leave (MSW-280).
    pub missed_edits: usize,
    /// Claims a person can still take. Every queue line reads this number.
    pub waiting_claims: usize,
    pub gaps: Vec<QueueGap>,
}

/// Coverage and gaps for the queue. A pair is exposed when the seen
/// ledger has a claim or a claimed miss. Expired offers and pre-claim skips
/// are gaps. Full pair coverage is T*(P-1) when nobody touches their own
/// track.
pub fn set_participant_ready(
    db: &Db,
    event_id: &str,
    user_id: &str,
    ready: bool,
    now: i64,
) -> Result<(), EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "ready")?;
    let transaction = begin(db)?;
    let mut participant = ParticipantRepo::get(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    participant.readiness = if ready {
        Readiness::Ready
    } else {
        Readiness::Paused
    };
    participant.updated_at = now;
    ParticipantRepo::upsert(&transaction, &participant)?;
    // D-118: the expiry count only orders the fill-in list, so a resume
    // keeps it.
    if ready {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Participant",
            "Participant ready",
            Some(user_id),
            "{}",
        )?;
    } else {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Participant",
            "Participant paused",
            Some(user_id),
            "{}",
        )?;
    }
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);
    Ok(())
}

pub fn queue_coverage(db: &Db, event_id: &str) -> Result<QueueCoverage, EngineError> {
    let event = load_event(db, event_id)?;
    if parse_settings(&event)?.mode != Mode::Queue {
        return Err(EngineError::NotQueueMode);
    }
    let settings = parse_settings(&event)?;
    let participants: Vec<ParticipantRecord> =
        ParticipantRepo::list_for_event(db.conn(), event_id)?
            .into_iter()
            .filter(|participant| {
                participant.membership == Membership::Active
                    && participant.role == Role::Participant
            })
            .collect();
    let tracks = TrackRepo::list_for_event(db.conn(), event_id)?;
    let seen = SeenRepo::list_for_event(db.conn(), event_id)?;
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let target_claims =
        crate::counts::claim_cap(settings.queue_claims_per_participant, tracks.len());
    let seen_per_person = claims_by_person(&seen);
    let mut gaps = Vec::new();
    for track in &tracks {
        for participant in &participants {
            if track.owner_id == participant.user_id {
                continue;
            }
            if seen.iter().any(|pair| {
                pair.track_code == track.code && pair.participant_id == participant.user_id
            }) {
                continue;
            }
            let latest = assignments
                .iter()
                .filter(|assignment| {
                    assignment.track_code == track.code
                        && assignment.participant_id == participant.user_id
                })
                .max_by_key(|assignment| assignment.updated_at);
            if latest.is_some_and(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Offered
                        | AssignmentStatus::Claimed
                        | AssignmentStatus::Overdue
                )
            }) {
                continue;
            }
            let reason = match latest.map(|assignment| assignment.status) {
                Some(AssignmentStatus::Expired) => "expired",
                Some(AssignmentStatus::SkippedBeforeClaim) => "skipped before claim",
                _ => {
                    if seen_per_person
                        .get(participant.user_id.as_str())
                        .copied()
                        .unwrap_or(0)
                        >= target_claims
                    {
                        "claim cap"
                    } else {
                        "not offered"
                    }
                }
            };
            gaps.push(QueueGap {
                track_code: track.code.clone(),
                participant_id: participant.user_id.clone(),
                reason: reason.to_string(),
            });
        }
    }
    let offered_pairs = assignments
        .iter()
        .filter(|assignment| assignment.status == AssignmentStatus::Offered)
        .map(|assignment| {
            (
                assignment.track_code.as_str(),
                assignment.participant_id.as_str(),
            )
        })
        .collect::<HashSet<_>>()
        .len();
    let claims = crate::counts::claims(&seen);
    // Measured from the same pairs the gaps enumerate, so a leaver moves both
    // the waiting line and the gap line (MSW-285).
    let possible_pairs = gaps.len() + claims + offered_pairs;
    Ok(QueueCoverage {
        tracks: tracks.len(),
        participants: participants.len(),
        exposed_pairs: claims,
        possible_pairs,
        offered_pairs,
        claimed_handoffs: claims,
        target_handoffs: participants.len().saturating_mul(target_claims),
        missed_edits: assignments
            .iter()
            .filter(|assignment| assignment.status == AssignmentStatus::SkippedAfterClaim)
            .map(|assignment| {
                (
                    assignment.track_code.as_str(),
                    assignment.participant_id.as_str(),
                )
            })
            .collect::<HashSet<_>>()
            .len(),
        waiting_claims: crate::counts::waiting_claims(
            &participants,
            &seen,
            target_claims,
            offered_pairs,
        ),
        gaps,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueRelease {
    /// The release slot of the day: 1 or 2.
    pub next_wave: u32,
    pub next_at: i64,
    /// The host-facing number of the next batch: the batches sent, plus 1.
    pub batch: u32,
}

fn batch_count_key(event_id: &str) -> String {
    format!("queue-batches:{event_id}")
}

/// The batches the queue sent: the start, each release, and each Send now.
fn batches_sent(conn: &Connection, event_id: &str) -> Result<u32, EngineError> {
    Ok(MetaRepo::get(conn, &batch_count_key(event_id))?
        .and_then(|value| value.parse().ok())
        .unwrap_or(0))
}

fn queue_release_parts(settings: &EventSettings) -> (u32, u32) {
    settings
        .queue_release_time
        .as_deref()
        .and_then(|value| {
            let hour = value.get(..2)?.parse::<u32>().ok()?;
            let minute = value.get(3..)?.parse::<u32>().ok()?;
            Some((hour, minute))
        })
        .unwrap_or((18, 0))
}

/// The two daily wave labels for a screen, from the one release setting and
/// the one wave offset. `next_queue_release` uses the same settings.
pub fn queue_release_wall_times(settings: &EventSettings) -> (String, String) {
    let (hour, minute) = queue_release_parts(settings);
    let minutes_in_day = 24 * 60;
    let first = i64::from(hour) * 60 + i64::from(minute);
    let offset = settings.queue_wave_offset_secs / 60;
    let second = (first + offset).rem_euclid(minutes_in_day);
    let label = |total: i64| format!("{:02}:{:02}", total / 60, total % 60);
    (label(first), label(second))
}

fn release_zone(settings: &EventSettings) -> Tz {
    settings
        .host_timezone
        .as_deref()
        .and_then(|zone| zone.parse::<Tz>().ok())
        .unwrap_or(chrono_tz::UTC)
}

/// The UTC instant of one local wall-clock time (D-042).
///
/// A time in a spring-forward gap moves forward to the first valid local time.
/// A time in a fall-back overlap uses the earlier offset.
fn local_release_instant(date: NaiveDate, hour: u32, minute: u32, zone: Tz) -> i64 {
    let naive = date.and_hms_opt(hour, minute, 0).unwrap_or_else(|| {
        // A hand-edited settings row can hold an impossible time. Use the
        // documented default instead of panicking.
        date.and_hms_opt(18, 0, 0)
            .expect("18:00 is always a valid wall-clock time")
    });
    match zone.from_local_datetime(&naive) {
        chrono::LocalResult::Single(value) => value.timestamp(),
        chrono::LocalResult::Ambiguous(earliest, _) => earliest.timestamp(),
        chrono::LocalResult::None => {
            // The wall-clock time is inside a spring-forward gap. Move the
            // time forward by the width of the gap, which keeps the minute.
            for step in 1..=180 {
                let shifted = naive + ChronoDuration::minutes(step);
                match zone.from_local_datetime(&shifted) {
                    chrono::LocalResult::Single(first_valid) => {
                        let before = first_valid - ChronoDuration::minutes(1);
                        let width = i64::from(
                            first_valid.offset().fix().local_minus_utc()
                                - before.offset().fix().local_minus_utc(),
                        );
                        let adjusted = naive + ChronoDuration::seconds(width);
                        return match zone.from_local_datetime(&adjusted) {
                            chrono::LocalResult::Single(value) => value.timestamp(),
                            chrono::LocalResult::Ambiguous(earliest, _) => earliest.timestamp(),
                            chrono::LocalResult::None => first_valid.timestamp(),
                        };
                    }
                    chrono::LocalResult::Ambiguous(earliest, _) => return earliest.timestamp(),
                    chrono::LocalResult::None => {}
                }
            }
            naive.and_utc().timestamp()
        }
    }
}

/// The first wave of the release day that contains `now`, and that local day.
fn queue_release_anchor(settings: &EventSettings, now: i64) -> (i64, NaiveDate) {
    let (hour, minute) = queue_release_parts(settings);
    let zone = release_zone(settings);
    let local_now = Utc
        .timestamp_opt(now, 0)
        .single()
        .unwrap_or_else(|| Utc.timestamp_opt(0, 0).unwrap())
        .with_timezone(&zone);
    let date = local_now.date_naive();
    (local_release_instant(date, hour, minute, zone), date)
}

/// The next release wave after `now`, with the local date that names its
/// wave key (MSW-113).
fn next_release_after(settings: &EventSettings, now: i64) -> (u32, i64, NaiveDate) {
    let (first, date) = queue_release_anchor(settings, now);
    let second = first + settings.queue_wave_offset_secs;
    if now < first {
        (1, first, date)
    } else if now < second {
        (2, second, date)
    } else {
        let (hour, minute) = queue_release_parts(settings);
        let tomorrow = date.succ_opt().unwrap_or(date);
        (
            1,
            local_release_instant(tomorrow, hour, minute, release_zone(settings)),
            tomorrow,
        )
    }
}

/// The next release wave at or after `now`. A pause that starts exactly on a
/// release instant still owes that wave.
pub(super) fn release_at_or_after(settings: &EventSettings, now: i64) -> (u32, i64, NaiveDate) {
    let (first, date) = queue_release_anchor(settings, now);
    let second = first + settings.queue_wave_offset_secs;
    if now <= first {
        (1, first, date)
    } else if now <= second {
        (2, second, date)
    } else {
        let (hour, minute) = queue_release_parts(settings);
        let tomorrow = date.succ_opt().unwrap_or(date);
        (
            1,
            local_release_instant(tomorrow, hour, minute, release_zone(settings)),
            tomorrow,
        )
    }
}

fn release_meta_key(event_id: &str, wave: u32, date: &str) -> String {
    format!("async-release:{event_id}:{date}:{wave}")
}

pub fn next_queue_release(db: &Db, event_id: &str, now: i64) -> Result<QueueRelease, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    if settings.mode != Mode::Queue {
        return Err(EngineError::NotQueueMode);
    }
    let batch = batches_sent(db.conn(), event_id)? + 1;
    // A paused release keeps its moved wall time until the next tick sends it.
    if let Some(pending) = paused_release(db, event_id)? {
        return Ok(QueueRelease {
            next_wave: pending.wave,
            next_at: pending.at,
            batch,
        });
    }
    let (next_wave, next_at, _) = next_release_after(&settings, now);
    Ok(QueueRelease {
        next_wave,
        next_at,
        batch,
    })
}

/// One release wave that the pause moved forward. The record survives until
/// the wave is sent, so a restart still sends it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct PausedRelease {
    pub(super) wave: u32,
    pub(super) at: i64,
    /// The local day that names the wave key, as `YYYY-MM-DD`.
    pub(super) date: String,
}

fn paused_release(db: &Db, event_id: &str) -> Result<Option<PausedRelease>, EngineError> {
    let Some(raw) = MetaRepo::get(db.conn(), &pause_release_key(event_id))? else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_str(&raw)?))
}

/// Dispatch the release wave that is due now. The host can call this from the
/// periodic worker. It never sends the same wave twice for one local day.
pub fn dispatch_queue_release(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<QueueWaveOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    if settings.mode != Mode::Queue {
        return Err(EngineError::NotQueueMode);
    }
    // A moved release keeps its own wave and its own day key. It never
    // dispatches before the moved wall time (MSW-113).
    if let Some(pending) = paused_release(db, event_id)? {
        if now < pending.at {
            return Ok(QueueWaveOutcome {
                offers: 0,
                effects: Vec::new(),
                skips: Vec::new(),
            });
        }
        require_state(&event, EventState::Active, "queue release", "active")?;
        let key = release_meta_key(event_id, pending.wave, &pending.date);
        let outcome = dispatch_release_wave(db, event_id, now, &key)?;
        MetaRepo::remove(db.conn(), &pause_release_key(event_id))?;
        return Ok(outcome.unwrap_or_default());
    }
    let (first, date) = queue_release_anchor(&settings, now);
    let second = first + settings.queue_wave_offset_secs;
    let wave = if now >= second {
        2
    } else if now >= first {
        1
    } else {
        return Ok(QueueWaveOutcome {
            offers: 0,
            effects: Vec::new(),
            skips: Vec::new(),
        });
    };
    let key = release_meta_key(event_id, wave, &date.format("%Y-%m-%d").to_string());
    require_state(&event, EventState::Active, "queue release", "active")?;
    Ok(dispatch_release_wave(db, event_id, now, &key)?.unwrap_or_default())
}

/// Send one release wave and record its day key in the same transaction.
/// `None` means the wave already went out.
fn dispatch_release_wave(
    db: &Db,
    event_id: &str,
    now: i64,
    key: &str,
) -> Result<Option<QueueWaveOutcome>, EngineError> {
    // The wave, the wave mark, and the audit commit together, so a failure
    // cannot send a wave twice or lose its mark.
    let transaction = begin(db)?;
    if MetaRepo::get(&transaction, key)?.is_some() {
        return Ok(None);
    }
    // A stopped queue sends no wave. The check reads the stop mark after
    // BEGIN IMMEDIATE, so a stop that commits first wins (MSW-279).
    if queue_stopped(&transaction, event_id)? {
        return Ok(None);
    }
    let sent = dispatch_queue_wave_in(&transaction, event_id, now, "worker").and_then(|outcome| {
        MetaRepo::set(&transaction, key, "1")?;
        // The host reads the running batch number, not the slot of the day.
        let batch = batches_sent(&transaction, event_id)?;
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "worker",
            "Async release batch",
            Some(&format!("Batch {batch}")),
            &serde_json::json!({ "wave": batch, "offers": outcome.offers }).to_string(),
        )?;
        Ok(outcome)
    });
    match sent {
        Ok(outcome) => {
            commit(transaction)?;
            Ok(Some(outcome))
        }
        Err(error) => {
            // The wave rolls back and runs again at the next tick. The host
            // log gets one entry for each failed wave (MSW-147).
            drop(transaction);
            record_failed_wave(db, event_id, key, &error, now)?;
            Err(error)
        }
    }
}

fn record_failed_wave(
    db: &Db,
    event_id: &str,
    key: &str,
    error: &EngineError,
    now: i64,
) -> Result<(), EngineError> {
    let failed_key = format!("{key}:failed");
    let transaction = begin(db)?;
    if MetaRepo::get(&transaction, &failed_key)?.is_some() {
        return Ok(());
    }
    MetaRepo::set(&transaction, &failed_key, "1")?;
    // The failed batch is the next one the host waits for.
    let batch = batches_sent(&transaction, event_id)? + 1;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "worker",
        "Async release batch failed",
        Some(&format!("Batch {batch}")),
        &serde_json::json!({ "wave": batch, "error": error.to_string() }).to_string(),
    )?;
    commit(transaction)
}

pub fn dispatch_queue_wave(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<QueueWaveOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "queue dispatch")?;
    if parse_settings(&event)?.mode != Mode::Queue {
        return Err(EngineError::NotQueueMode);
    }
    let transaction = begin(db)?;
    if queue_stopped(&transaction, event_id)? {
        return Err(EngineError::QueueStopped);
    }
    let outcome = dispatch_queue_wave_in(&transaction, event_id, now, "Host")?;
    commit(transaction)?;
    Ok(outcome)
}

/// How many offers a batch sent now would make. The preview runs the real
/// batch in a transaction and rolls it back, so the count is the count of the
/// batch, never a guess (D-079), and nothing changes. A stopped queue sends no
/// batch, so its preview is 0. The host's next call reads it: a call to send a
/// batch that sends nothing is a dead end.
pub fn queue_wave_preview(db: &Db, event_id: &str, now: i64) -> Result<usize, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(&event, EventState::Active, "queue batch preview", "active")?;
    if parse_settings(&event)?.mode != Mode::Queue {
        return Err(EngineError::NotQueueMode);
    }
    // Deferred: the mission poll reads this, and a read must not wait for the
    // write lock before it writes the rows that it rolls back.
    let transaction = Transaction::new_unchecked(db.conn(), TransactionBehavior::Deferred)
        .map_err(DbError::from)?;
    if queue_stopped(&transaction, event_id)? {
        return Ok(0);
    }
    let offers = dispatch_queue_wave_in(&transaction, event_id, now, "preview")?.offers;
    transaction.rollback().map_err(DbError::from)?;
    Ok(offers)
}

/// The same preview on a connection that already holds a write transaction
/// (the reveal gate). A savepoint rolls the probe back, so the reveal and the
/// probe share one lock (D-124, R5 host M5).
pub(crate) fn queue_wave_offers_in(
    conn: &Connection,
    event_id: &str,
    now: i64,
) -> Result<usize, EngineError> {
    queue_wave_offers_gated_in(conn, event_id, now, false)
}

/// How many offers a paused event would send after a resume. The preview
/// reads the same state as the active preview and rolls it back, so a
/// finished queue is done before the host resumes it (R10-1).
fn queue_wave_offers_while_paused_in(
    conn: &Connection,
    event_id: &str,
    now: i64,
) -> Result<usize, EngineError> {
    queue_wave_offers_gated_in(conn, event_id, now, true)
}

fn queue_wave_offers_gated_in(
    conn: &Connection,
    event_id: &str,
    now: i64,
    allow_paused: bool,
) -> Result<usize, EngineError> {
    conn.execute_batch("SAVEPOINT queue_preview")
        .map_err(DbError::from)?;
    let result = dispatch_queue_wave_gated_in(conn, event_id, now, "preview", allow_paused)
        .map(|wave| wave.offers);
    let rolled_back = conn.execute_batch("ROLLBACK TO queue_preview; RELEASE queue_preview");
    let offers = result?;
    rolled_back.map_err(DbError::from)?;
    Ok(offers)
}

/// What a queue can still do, for participant and host copy (D-125).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuePhase {
    /// The queue can still send an offer now or later.
    Running,
    /// The host stopped the queue.
    Stopped,
    /// Every track is resolved and no offer can go out.
    Done,
}

/// Read the queue phase. A stopped queue is stopped even while it is paused.
/// A paused queue that is not stopped reads as running: the state says that
/// the host paused it.
pub fn queue_phase(db: &Db, event_id: &str, now: i64) -> Result<QueuePhase, EngineError> {
    let event = load_event(db, event_id)?;
    queue_phase_in(db.conn(), event_id, event.state, now)
}

/// [`queue_phase`] on a connection.
pub(crate) fn queue_phase_in(
    conn: &Connection,
    event_id: &str,
    state: EventState,
    now: i64,
) -> Result<QueuePhase, EngineError> {
    // After the reveal no offer can go out, so the queue is over even if a
    // stale stop mark is absent.
    if matches!(state, EventState::Reveal | EventState::Archived) {
        return Ok(QueuePhase::Done);
    }
    if queue_stopped(conn, event_id)? {
        return Ok(QueuePhase::Stopped);
    }
    if state == EventState::Paused && queue_done_in(conn, event_id, state, now)? {
        return Ok(QueuePhase::Done);
    }
    if state != EventState::Active
        || !AssignmentRepo::list_active(conn, event_id)?.is_empty()
        || queue_has_paused_people(conn, event_id)?
    {
        return Ok(QueuePhase::Running);
    }
    if queue_wave_offers_in(conn, event_id, now)? == 0 {
        return Ok(QueuePhase::Done);
    }
    Ok(QueuePhase::Running)
}

/// True when an active queue participant paused their own offers. The queue
/// can resume them, so it is not done (D-125).
fn queue_has_paused_people(conn: &Connection, event_id: &str) -> Result<bool, EngineError> {
    Ok(ParticipantRepo::list_for_event(conn, event_id)?
        .iter()
        .any(|p| {
            p.membership == Membership::Active
                && p.role == Role::Participant
                && p.readiness == Readiness::Paused
        }))
}

/// True when the host stopped the queue (D-125). The stop stays until the
/// host starts a new queue.
pub(crate) fn queue_stopped_in(conn: &Connection, event_id: &str) -> Result<bool, EngineError> {
    queue_stopped(conn, event_id)
}

/// True when the queue sent its first wave. A paused signup is not started,
/// so it cannot be stopped or published (D-126, R9-3).
pub(crate) fn queue_started_in(conn: &Connection, event_id: &str) -> Result<bool, EngineError> {
    Ok(batches_sent(conn, event_id)? > 0)
}

/// True when the queue can take no more offers now: the host stopped it, or
/// no wave can offer a track and no turn is open (D-124). A paused queue is
/// not done, because the host can resume it.
pub fn queue_done(db: &Db, event_id: &str, now: i64) -> Result<bool, EngineError> {
    let event = load_event(db, event_id)?;
    if parse_settings(&event)?.mode != Mode::Queue {
        return Err(EngineError::NotQueueMode);
    }
    queue_done_in(db.conn(), event_id, event.state, now)
}

/// [`queue_done`] on a connection, for a caller that already holds the write
/// transaction (the reveal gate). A stopped queue is done only when no turn
/// is open: the reveal still waits for the open turns (D-124, R7 host M1).
pub(crate) fn queue_done_in(
    conn: &Connection,
    event_id: &str,
    state: EventState,
    now: i64,
) -> Result<bool, EngineError> {
    if matches!(state, EventState::Reveal | EventState::Archived) {
        return Ok(true);
    }
    let active = !AssignmentRepo::list_active(conn, event_id)?.is_empty();
    if queue_stopped(conn, event_id)? {
        return Ok(!active);
    }
    if state == EventState::Paused {
        // A started queue whose turns are all resolved can still publish, but
        // a paused signup cannot (D-126). A finished queue keeps its tracks
        // Submitted, so the same no-wave preview as the active branch decides
        // (R10-1). A person who paused their own offers keeps the queue open.
        if active || !queue_started_in(conn, event_id)? || queue_has_paused_people(conn, event_id)?
        {
            return Ok(false);
        }
        if super::paused_signup_in(conn, event_id, state)? {
            return Ok(false);
        }
        return Ok(queue_wave_offers_while_paused_in(conn, event_id, now)? == 0);
    }
    if state != EventState::Active || active || queue_has_paused_people(conn, event_id)? {
        return Ok(false);
    }
    Ok(queue_wave_offers_in(conn, event_id, now)? == 0)
}

/// One track that a queue reveal still waits on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueTrackOut {
    pub code: String,
    pub label: String,
    /// The zero-based exchange round of the open turn, when someone holds it.
    pub round: Option<u32>,
}

/// The host labels of the tracks that the queue still waits on (D-124).
/// Empty when the queue is done. After a stop, only the tracks with an open
/// turn remain, because the stop ends every other wait (R7 host M1).
pub fn queue_tracks_out(db: &Db, event_id: &str, now: i64) -> Result<Vec<String>, EngineError> {
    Ok(queue_tracks_out_detail(db, event_id, now)?
        .into_iter()
        .map(|track| track.label)
        .collect())
}

/// [`queue_tracks_out`] with the code and open turn of each track, so the host
/// page links a blocker to the turn that resolves it (MSW-213).
pub fn queue_tracks_out_detail(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<Vec<QueueTrackOut>, EngineError> {
    if queue_stopped(db.conn(), event_id)? {
        return queue_open_turns_in(db.conn(), event_id);
    }
    if queue_done(db, event_id, now)? {
        return Ok(Vec::new());
    }
    queue_tracks_out_detail_in(db.conn(), event_id)
}

/// [`queue_tracks_out`] on a connection.
pub(crate) fn queue_tracks_out_in(
    conn: &Connection,
    event_id: &str,
) -> Result<Vec<String>, EngineError> {
    Ok(queue_tracks_out_detail_in(conn, event_id)?
        .into_iter()
        .map(|track| track.label)
        .collect())
}

fn queue_tracks_out_detail_in(
    conn: &Connection,
    event_id: &str,
) -> Result<Vec<QueueTrackOut>, EngineError> {
    let active = AssignmentRepo::list_active(conn, event_id)?;
    let tracks = TrackRepo::list_for_event(conn, event_id)?;
    Ok(tracks
        .iter()
        .filter(|track| !matches!(track.state, TrackState::Final | TrackState::Retired))
        .map(|track| QueueTrackOut {
            code: track.code.clone(),
            label: crate::copy::track_label(conn, event_id, &track.code),
            round: active
                .iter()
                .find(|assignment| assignment.track_code == track.code)
                .map(|assignment| assignment.round),
        })
        .collect())
}

/// The tracks whose turn is open now, without duplicates.
fn queue_open_turns_in(
    conn: &Connection,
    event_id: &str,
) -> Result<Vec<QueueTrackOut>, EngineError> {
    let mut turns: Vec<QueueTrackOut> = Vec::new();
    for assignment in AssignmentRepo::list_active(conn, event_id)? {
        if turns.iter().any(|turn| turn.code == assignment.track_code) {
            continue;
        }
        turns.push(QueueTrackOut {
            code: assignment.track_code.clone(),
            label: crate::copy::track_label(conn, event_id, &assignment.track_code),
            round: Some(assignment.round),
        });
    }
    Ok(turns)
}

/// The readiness pass of a queue wave: who can receive an offer now, and
/// why each other person waits.
struct ReadinessPass<'a> {
    conn: &'a Connection,
    event_id: &'a str,
    now: i64,
    participants: &'a [ParticipantRecord],
    claims: &'a HashMap<&'a str, usize>,
    settings: &'a EventSettings,
    locked_at: i64,
}

impl<'a> ReadinessPass<'a> {
    fn run(&self) -> Result<(Vec<&'a ParticipantRecord>, Vec<QueueSkip>), EngineError> {
        let mut ready: Vec<&ParticipantRecord> = Vec::new();
        let mut skips: Vec<QueueSkip> = Vec::new();
        for participant in self.participants {
            if participant.membership != Membership::Active
                || participant.readiness != Readiness::Ready
            {
                continue;
            }
            if crate::blocks::is_blocked(self.conn, self.event_id, &participant.user_id)? {
                skips.push(QueueSkip {
                    participant_id: participant.user_id.clone(),
                    reason: "the person is on the block list".to_string(),
                });
                continue;
            }
            // REQ-ASYNC-004: the claim cap is a hard limit (MSW-153). A person
            // who joined with a late seed has one more claim (MSW-091).
            if let Some(cap) = self
                .settings
                .queue_claims_per_participant
                .map(|cap| cap + u32::from(participant.created_at > self.locked_at))
                && self
                    .claims
                    .get(participant.user_id.as_str())
                    .copied()
                    .unwrap_or(0)
                    >= cap as usize
            {
                skips.push(QueueSkip {
                    participant_id: participant.user_id.clone(),
                    reason: format!("the claim cap of {cap} is reached"),
                });
                // Tell the participant once, not at every wave.
                let told = format!("claim-cap-dm:{}:{}", self.event_id, participant.user_id);
                if MetaRepo::get(self.conn, &told)?.is_none() {
                    MetaRepo::set(self.conn, &told, "1")?;
                    enqueue_effect(
                        self.conn,
                        self.event_id,
                        &Effect::Dm {
                            user_id: participant.user_id.clone(),
                            content: {
                                let tracks = if cap == 1 { "track" } else { "tracks" };
                                format!(
                                    "You have no claims left in this event: you took all {cap} {tracks} you can get. No more tracks come to you. Finish any track you hold now."
                                )
                            },
                            file_ask: false,
                        },
                        self.now,
                    )?;
                }
                continue;
            }
            ready.push(participant);
        }
        Ok((ready, skips))
    }
}

/// One queue wave inside the caller's write transaction. Every input is read
/// here, after BEGIN IMMEDIATE, so a pause, a leave, or an expiry that
/// another writer commits first is visible to the wave (MSW-156).
pub(super) fn dispatch_queue_wave_in(
    conn: &Connection,
    event_id: &str,
    now: i64,
    actor: &str,
) -> Result<QueueWaveOutcome, EngineError> {
    dispatch_queue_wave_gated_in(conn, event_id, now, actor, false)
}

/// [`dispatch_queue_wave_in`] with the state gate for a paused preview. The
/// preview rolls every write back, so it can read a paused event as active
/// without changing it (R10-1).
fn dispatch_queue_wave_gated_in(
    conn: &Connection,
    event_id: &str,
    now: i64,
    actor: &str,
    allow_paused: bool,
) -> Result<QueueWaveOutcome, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if event.state != EventState::Active && !(allow_paused && event.state == EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "queue dispatch",
            state: event.state,
            expected: "active",
        });
    }
    let settings = parse_settings(&event)?;
    if settings.mode != Mode::Queue {
        return Err(EngineError::NotQueueMode);
    }
    // Each batch counts once, even an empty one. A preview rolls it back.
    MetaRepo::set(
        conn,
        &batch_count_key(event_id),
        &(batches_sent(conn, event_id)? + 1).to_string(),
    )?;
    let participants = ParticipantRepo::list_for_event(conn, event_id)?;
    // A person or a track that came after the roster lock is late (MSW-091).
    let locked_at = EventRepo::seed_round_closed_at(conn, event_id)?.unwrap_or(i64::MAX);
    let seen_pairs = SeenRepo::list_for_event(conn, event_id)?;
    let claims = claims_by_person(&seen_pairs);
    // D-058: a linked account is the same person. The wave reads the union of
    // the accounts for the seen set, the own-track set, and the expired set,
    // so `insert_offer` never meets a pair that the filter allowed (R5
    // participant M3). A whole wave must not roll back because of a link.
    let mut linked: HashMap<String, Vec<String>> = HashMap::new();
    for record in LinkRepo::list_for_event(conn, event_id)? {
        if record.unlinked_at.is_some() {
            continue;
        }
        linked
            .entry(record.participant_id.clone())
            .or_default()
            .push(record.linked_id.clone());
        linked
            .entry(record.linked_id.clone())
            .or_default()
            .push(record.participant_id.clone());
    }
    let group_of = |user_id: &str| -> Vec<String> {
        match linked.get(user_id) {
            Some(others) => std::iter::once(user_id.to_string())
                .chain(others.iter().cloned())
                .collect(),
            None => vec![user_id.to_string()],
        }
    };
    let (ready, mut skips) = ReadinessPass {
        conn,
        event_id,
        now,
        participants: &participants,
        claims: &claims,
        settings: &settings,
        locked_at,
    }
    .run()?;
    if ready.is_empty() {
        return Ok(QueueWaveOutcome {
            offers: 0,
            effects: Vec::new(),
            skips,
        });
    }
    let assignments = AssignmentRepo::list_for_event(conn, event_id)?;
    let active = AssignmentRepo::list_active(conn, event_id)?;
    let active_people: HashSet<&str> = active
        .iter()
        .map(|assignment| assignment.participant_id.as_str())
        .collect();
    let active_tracks: HashSet<&str> = active
        .iter()
        .map(|assignment| assignment.track_code.as_str())
        .collect();
    let seen: HashSet<(&str, &str)> = seen_pairs
        .iter()
        .map(|pair| (pair.track_code.as_str(), pair.participant_id.as_str()))
        .collect();
    let expired_pairs = ExpiredPairRepo::list_for_event(conn, event_id)?;
    let expired: HashMap<(&str, &str), &ExpiredPairRecord> = expired_pairs
        .iter()
        .map(|pair| {
            (
                (pair.track_code.as_str(), pair.participant_id.as_str()),
                pair,
            )
        })
        .collect();
    let tracks: Vec<TrackRecord> = TrackRepo::list_for_event(conn, event_id)?
        .into_iter()
        .filter(|track| {
            !matches!(track.state, TrackState::Final | TrackState::Retired)
                && !active_tracks.contains(track.code.as_str())
        })
        .collect();

    let mut holders: HashMap<&str, HashSet<&str>> = HashMap::new();
    for track in &tracks {
        holders
            .entry(track.code.as_str())
            .or_default()
            .insert(track.owner_id.as_str());
    }
    for assignment in &assignments {
        if assignment.claimed_at.is_some()
            || matches!(
                assignment.status,
                AssignmentStatus::Claimed | AssignmentStatus::Submitted | AssignmentStatus::Overdue
            )
        {
            holders
                .entry(assignment.track_code.as_str())
                .or_default()
                .insert(assignment.participant_id.as_str());
        }
    }
    let mut pair_counts: HashMap<(&str, &str), u32> = HashMap::new();
    for set in holders.values() {
        let mut people: Vec<&str> = set.iter().copied().collect();
        people.sort_unstable();
        for left in 0..people.len() {
            for right in (left + 1)..people.len() {
                *pair_counts
                    .entry(ordered_pair(people[left], people[right]))
                    .or_default() += 1;
            }
        }
    }

    let ready_people: Vec<ParticipantId> = ready
        .iter()
        .filter(|participant| !active_people.contains(participant.user_id.as_str()))
        .map(|participant| ParticipantId::new(participant.user_id.clone()))
        .collect();
    let pair_meetings = |participant: &str, track: &str| -> u32 {
        let mut meetings = 0u32;
        if let Some(people) = holders.get(track) {
            for other in people {
                if *other == participant {
                    continue;
                }
                meetings += pair_counts
                    .get(&ordered_pair(participant, other))
                    .copied()
                    .unwrap_or(0);
            }
        }
        meetings
    };
    // A late track in a capped event goes first until it has its minimum
    // editors (MSW-091). A late track is one that joined after the roster
    // lock.
    let below_minimum: HashSet<&str> = match settings.queue_claims_per_participant {
        Some(cap) => {
            let minimum = (cap as usize).min(participants.len().saturating_sub(1));
            tracks
                .iter()
                .filter(|track| track.created_at > locked_at)
                .filter(|track| {
                    seen_pairs
                        .iter()
                        .filter(|pair| pair.track_code == track.code)
                        .count()
                        < minimum
                })
                .map(|track| track.code.as_str())
                .collect()
        }
        None => HashSet::new(),
    };
    // The base options exclude every expired pair. D-117/D-118: an expired
    // pair comes back only as a last resort, when no other person can take
    // the track (fixed behaviour, no setting).
    let mut base: BTreeMap<ParticipantId, Vec<QueueCandidate>> = BTreeMap::new();
    for participant in &ready_people {
        let mut options = Vec::new();
        let group = group_of(&participant.0);
        for track in &tracks {
            if group.iter().any(|account| account == &track.owner_id)
                || group
                    .iter()
                    .any(|account| seen.contains(&(track.code.as_str(), account.as_str())))
                || group
                    .iter()
                    .any(|account| expired.contains_key(&(track.code.as_str(), account.as_str())))
            {
                continue;
            }
            options.push(QueueCandidate {
                track: TrackCode::new(track.code.clone()),
                pair_meetings: pair_meetings(&participant.0, track.code.as_str()),
                below_minimum: below_minimum.contains(track.code.as_str()),
            });
        }
        if !options.is_empty() {
            base.insert(participant.clone(), options);
        }
    }
    let tracks_with_candidate: HashSet<String> = base
        .values()
        .flat_map(|options| options.iter().map(|candidate| candidate.track.0.clone()))
        .collect();
    let mut offer_reasons: HashMap<(String, String), &'static str> = HashMap::new();
    let mut candidates = base;
    for participant in &ready_people {
        let mut options = candidates.get(participant).cloned().unwrap_or_default();
        let group = group_of(&participant.0);
        for track in &tracks {
            if group.iter().any(|account| account == &track.owner_id)
                || group
                    .iter()
                    .any(|account| seen.contains(&(track.code.as_str(), account.as_str())))
            {
                continue;
            }
            if !group
                .iter()
                .any(|account| expired.contains_key(&(track.code.as_str(), account.as_str())))
            {
                continue;
            }
            let (allowed, reason) = (
                !tracks_with_candidate.contains(&track.code),
                "re-offer as a last resort",
            );
            if !allowed
                || options
                    .iter()
                    .any(|candidate| candidate.track.0 == track.code)
            {
                continue;
            }
            options.push(QueueCandidate {
                track: TrackCode::new(track.code.clone()),
                pair_meetings: pair_meetings(&participant.0, track.code.as_str()),
                below_minimum: below_minimum.contains(track.code.as_str()),
            });
            offer_reasons.insert((participant.0.clone(), track.code.clone()), reason);
        }
        if !options.is_empty() {
            candidates.insert(participant.clone(), options);
        }
    }

    let choices = choose_queue_offers(
        &ready_people,
        &candidates,
        event.seed.wrapping_add(now as u64),
    );
    let chosen: HashSet<&str> = choices
        .iter()
        .map(|choice| choice.participant.0.as_str())
        .collect();
    for participant in &ready_people {
        if !chosen.contains(participant.0.as_str()) {
            skips.push(QueueSkip {
                participant_id: participant.0.clone(),
                reason: "no eligible track; an expired pair returns only as a last resort"
                    .to_string(),
            });
        }
    }
    if choices.is_empty() {
        return Ok(QueueWaveOutcome {
            offers: 0,
            effects: Vec::new(),
            skips,
        });
    }
    let round = assignments
        .iter()
        .map(|assignment| assignment.round)
        .max()
        .map(|round| round + 1)
        .unwrap_or(0);
    let mut effects = Vec::with_capacity(choices.len());
    for choice in &choices {
        let id = assignment_id(event_id, round, &choice.track.0);
        let due_at = now + settings.claim_window_secs;
        if let Err(error) = insert_offer(
            conn,
            &AssignmentRecord {
                id: id.clone(),
                event_id: event_id.to_string(),
                track_code: choice.track.0.clone(),
                participant_id: choice.participant.0.clone(),
                round,
                status: AssignmentStatus::Offered,
                offered_at: now,
                claimed_at: None,
                due_at: Some(due_at),
                submitted_at: None,
                created_at: now,
                updated_at: now,
                extension_secs: 0,
                claim_deadline_at: Some(due_at),
                late_by_host: false,
            },
        ) {
            // D-058: a link can make a pair that the per-account filter did
            // not see. Skip that choice and keep the wave; one linked pair
            // must never roll back every offer in the batch (R5 participant
            // M3).
            let reason = match &error {
                EngineError::SeenPairOffer { .. } => Some("the seen ledger already has this pair"),
                EngineError::OwnTrackOffer { .. } => {
                    Some("the person or a linked account seeded this track")
                }
                _ => None,
            };
            if let Some(reason) = reason {
                AuditRepo::insert(
                    conn,
                    event_id,
                    now,
                    "worker",
                    "Async empty spot skipped",
                    Some(&choice.track.0),
                    &serde_json::json!({
                        "round": round,
                        "trackCode": choice.track.0,
                        "participantId": choice.participant.0,
                        "reason": reason,
                    })
                    .to_string(),
                )?;
                continue;
            }
            return Err(error);
        }
        let reason = offer_reasons
            .get(&(choice.participant.0.clone(), choice.track.0.clone()))
            .copied()
            .unwrap_or("eligible track");
        AuditRepo::insert(
            conn,
            event_id,
            now,
            "worker",
            "Async offer",
            Some(&choice.track.0),
            &serde_json::json!({
                "round": round,
                "trackCode": choice.track.0,
                "participantId": choice.participant.0,
                "reason": reason,
            })
            .to_string(),
        )?;
        move_track(conn, event_id, &choice.track.0, TrackState::Offered)?;
        let effect = Effect::Offer {
            user_id: choice.participant.0.clone(),
            event_id: event_id.to_string(),
            assignment_id: id,
            track_code: choice.track.0.clone(),
            due_at,
            claim_window_secs: settings.claim_window_secs,
        };
        enqueue_effect(conn, event_id, &effect, now)?;
        effects.push(effect);
    }
    AuditRepo::insert(
        conn,
        event_id,
        now,
        actor,
        "Async batch sent",
        None,
        &serde_json::json!({
            "offers": effects.len(),
            "round": round,
            "reason": if actor == "Host" {
                "The host sent a batch of queue offers."
            } else {
                "The bot sent a batch of queue offers."
            },
            "skips": skips.iter().map(|skip| serde_json::json!({
                "participantId": skip.participant_id,
                "reason": skip.reason,
            })).collect::<Vec<_>>(),
        })
        .to_string(),
    )?;
    Ok(QueueWaveOutcome {
        offers: effects.len(),
        effects,
        skips,
    })
}

/// The claims of each participant: every seen pair, so a claim, a
/// submission, and a skip after a claim count. A pre-claim skip and an
/// expired offer do not. The dispatch cap and the coverage report share it.
fn claims_by_person(seen: &[swap_db::SeenPairRecord]) -> HashMap<&str, usize> {
    let mut claims: HashMap<&str, usize> = HashMap::new();
    for pair in seen {
        *claims.entry(pair.participant_id.as_str()).or_default() += 1;
    }
    claims
}

fn ordered_pair<'a>(left: &'a str, right: &'a str) -> (&'a str, &'a str) {
    if left <= right {
        (left, right)
    } else {
        (right, left)
    }
}
