//! Track titles and notes.

use std::collections::HashMap;

use swap_core::{AssignmentStatus, EventState};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Connection, Db, EventRepo, MetaRepo,
    ParticipantRepo, PlanRepo, TrackCommentRecord, TrackCommentRepo, TrackRepo, TrackTitleRecord,
    TrackTitleRepo,
};

use super::{EngineError, HOST_COMMENT_AUTHOR, begin, commit, load_event, open_event_in};
use crate::delivery::enqueue_effect;
use crate::effects::{Effect, PromptAction};
use crate::settings::Mode;

/// How long the final editors have to name the tracks after the queue stops
/// or finishes (D-125). Publish is not blocked by a missing title, so this is
/// a short last call, not a gate.
pub const QUEUE_TITLE_WINDOW_SECS: i64 = 24 * 60 * 60;

pub fn set_track_title(
    db: &Db,
    event_id: &str,
    track_code: &str,
    title: &str,
    actor_id: &str,
    now: i64,
) -> Result<TrackTitleRecord, EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(event.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "title",
            state: event.state,
            expected: "active or paused",
        });
    }
    let title = title.trim();
    if title.is_empty() {
        return Err(EngineError::EmptyTitle);
    }
    if title.chars().count() > 80 {
        return Err(EngineError::TitleTooLong);
    }
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "title")?;
    let track = TrackRepo::get(&transaction, event_id, track_code)?
        .ok_or_else(|| EngineError::TrackNotFound(track_code.to_string()))?;
    if actor_id != "host" {
        // D-124: only the final editor names the track before the reveal.
        // D-125: the final editor can change the name until the reveal.
        if !is_final_editor_in(&transaction, event_id, track_code, actor_id)? {
            return Err(EngineError::NotTitleHolder);
        }
        if !title_open_in(&transaction, event_id)? {
            return Err(EngineError::QueueTitlesNotOpen);
        }
    }
    let previous = TrackTitleRepo::get(&transaction, event_id, track_code)?;
    let record = TrackTitleRecord {
        event_id: event_id.to_string(),
        track_code: track.code,
        title: title.to_string(),
        set_by: actor_id.to_string(),
        created_at: now,
    };
    TrackTitleRepo::upsert(&transaction, &record)?;
    let (action, detail) = (
        if previous.is_some() {
            "Track title changed"
        } else {
            "Track title set"
        },
        serde_json::json!({
            "trackCode": track_code,
            "actor": actor_id,
            "fallback": false,
            "previous": previous.as_ref().map(|title| title.title.clone()),
            "reason": if previous.is_some() {
                "The final editor changed the title before the reveal."
            } else if actor_id == "host" {
                "The host named the track."
            } else {
                "The person editing named the track."
            }
        }),
    );
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        if actor_id == "host" { "Host" } else { actor_id },
        action,
        None,
        &detail.to_string(),
    )?;
    commit(transaction)?;
    Ok(record)
}

pub fn set_track_title_for_user(
    db: &Db,
    event_id: &str,
    user_id: &str,
    title: &str,
    now: i64,
) -> Result<TrackTitleRecord, EngineError> {
    let (candidates, _) = title_candidates_in(db.conn(), event_id, user_id)?;
    let track_code = match candidates.as_slice() {
        [] => return Err(EngineError::NotTitleHolder),
        [only] => only.clone(),
        _ => return Err(EngineError::TitleTrackChoice(candidates)),
    };
    set_track_title(db, event_id, &track_code, title, user_id, now)
}

/// Set a title for one of the person's final edits. The optional track code
/// picks the track; the person must hold its final edit (D-124, D-125).
pub fn set_track_title_for_user_on_track(
    db: &Db,
    event_id: &str,
    user_id: &str,
    track_code: Option<&str>,
    title: &str,
    now: i64,
) -> Result<TrackTitleRecord, EngineError> {
    if let Some(track_code) = track_code {
        return set_track_title(db, event_id, track_code, title, user_id, now);
    }
    set_track_title_for_user(db, event_id, user_id, title, now)
}

/// The tracks that wait for an untitled final edit from this person, and
/// whether the person holds any final edit. D-124: only the final editor is
/// asked, so a track waits only when this person holds its final edit.
pub fn titles_waiting(
    db: &Db,
    event_id: &str,
    user_id: &str,
) -> Result<(Vec<String>, bool), EngineError> {
    titles_waiting_in(db.conn(), event_id, user_id)
}

/// [`titles_waiting`] on a connection.
pub(crate) fn titles_waiting_in(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
) -> Result<(Vec<String>, bool), EngineError> {
    let final_edits = final_edits_in(conn, event_id)?;
    let mut waiting = Vec::new();
    let mut holds_final = false;
    let title_open = title_open_in(conn, event_id)?;
    for assignment in &final_edits {
        if assignment.participant_id != user_id {
            continue;
        }
        holds_final = true;
        if title_open && TrackTitleRepo::get(conn, event_id, &assignment.track_code)?.is_none() {
            waiting.push(assignment.track_code.clone());
        }
    }
    Ok((waiting, holds_final))
}

/// The tracks that this person can name now, titled or untitled (D-125). A
/// final editor can change the name until the reveal.
pub fn title_candidates(
    db: &Db,
    event_id: &str,
    user_id: &str,
) -> Result<(Vec<String>, bool), EngineError> {
    title_candidates_in(db.conn(), event_id, user_id)
}

fn title_candidates_in(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
) -> Result<(Vec<String>, bool), EngineError> {
    if !title_open_in(conn, event_id)? {
        return Ok((Vec::new(), false));
    }
    let final_edits = final_edits_in(conn, event_id)?;
    let mut candidates = Vec::new();
    let mut holds_final = false;
    for assignment in &final_edits {
        if assignment.participant_id != user_id {
            continue;
        }
        holds_final = true;
        candidates.push(assignment.track_code.clone());
    }
    Ok((candidates, holds_final))
}

/// True when the person holds the final submitted edit of the track (D-124).
pub fn is_final_editor(
    db: &Db,
    event_id: &str,
    track_code: &str,
    user_id: &str,
) -> Result<bool, EngineError> {
    is_final_editor_in(db.conn(), event_id, track_code, user_id)
}

pub(crate) fn is_final_editor_in(
    conn: &Connection,
    event_id: &str,
    track_code: &str,
    user_id: &str,
) -> Result<bool, EngineError> {
    Ok(final_edits_in(conn, event_id)?.iter().any(|assignment| {
        assignment.track_code == track_code && assignment.participant_id == user_id
    }))
}

/// The final submitted edit of each track. In rounds mode that is the plan's
/// last round. In queue mode it is the track's latest submitted turn; the
/// queue asks its final editors when the host stops it or it finishes
/// (D-125).
fn final_edits_in(conn: &Connection, event_id: &str) -> Result<Vec<AssignmentRecord>, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = super::parse_settings(&event)?;
    let assignments = AssignmentRepo::list_for_event(conn, event_id)?;
    if settings.mode == Mode::Queue {
        // Someone still holds the track: its final editor is not known.
        let held: std::collections::HashSet<String> = assignments
            .iter()
            .filter(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Offered
                        | AssignmentStatus::Claimed
                        | AssignmentStatus::Overdue
                )
            })
            .map(|assignment| assignment.track_code.clone())
            .collect();
        let mut latest: HashMap<String, AssignmentRecord> = HashMap::new();
        for assignment in assignments {
            if assignment.status != AssignmentStatus::Submitted
                || held.contains(&assignment.track_code)
            {
                continue;
            }
            let replace = latest.get(&assignment.track_code).is_none_or(|current| {
                (assignment.round, assignment.updated_at) > (current.round, current.updated_at)
            });
            if replace {
                latest.insert(assignment.track_code.clone(), assignment);
            }
        }
        return Ok(latest.into_values().collect());
    }
    let Some(plan) = PlanRepo::latest(conn, event_id)? else {
        return Ok(Vec::new());
    };
    let final_round = plan.rounds.saturating_sub(1);
    Ok(assignments
        .into_iter()
        .filter(|assignment| {
            assignment.round == final_round && assignment.status == AssignmentStatus::Submitted
        })
        .collect())
}

/// True when a participant can name a track now. Rounds mode opens titles
/// when the final round opens. Queue mode opens them when the title round
/// starts, after the stop or the finish (D-125).
pub(crate) fn title_open_in(conn: &Connection, event_id: &str) -> Result<bool, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    // The album is out: a name typed now could never be saved.
    if matches!(
        event.state,
        swap_core::EventState::Reveal | swap_core::EventState::Archived
    ) {
        return Ok(false);
    }
    if super::parse_settings(&event)?.mode != Mode::Queue {
        return Ok(true);
    }
    Ok(queue_title_deadline_in(conn, event_id)?.is_some())
}

fn queue_title_key(event_id: &str) -> String {
    format!("queue_titles:{event_id}")
}

/// The deadline of the queue title round, when it has started (D-125).
pub fn queue_title_deadline(db: &Db, event_id: &str) -> Result<Option<i64>, EngineError> {
    queue_title_deadline_in(db.conn(), event_id)
}

/// True when the 24-hour title window has passed at the judgement clock. The
/// title stays advisory: the host may publish, and the final editor can still
/// rename the track until the reveal (D-126, R7 host M6).
pub fn queue_title_window_passed(db: &Db, event_id: &str, now: i64) -> Result<bool, EngineError> {
    let clock = super::deadline_clock(db.conn(), event_id, now)?;
    Ok(queue_title_deadline_in(db.conn(), event_id)?.is_some_and(|due| clock > due))
}

pub(crate) fn queue_title_deadline_in(
    conn: &Connection,
    event_id: &str,
) -> Result<Option<i64>, EngineError> {
    Ok(MetaRepo::get(conn, &queue_title_key(event_id))?.and_then(|raw| raw.parse().ok()))
}

/// Move the queue title deadline by the pause length (D-126). A stop during a
/// pause gives the final editors the full window after the resume.
pub(crate) fn shift_queue_title_deadline(
    conn: &Connection,
    event_id: &str,
    shift: i64,
) -> Result<(), EngineError> {
    if let Some(due) = queue_title_deadline_in(conn, event_id)? {
        MetaRepo::set(conn, &queue_title_key(event_id), &(due + shift).to_string())?;
    }
    Ok(())
}

/// What one queue title round did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueueTitleOutcome {
    /// Final editors that got a title ask.
    pub asked: usize,
    pub due_at: Option<i64>,
    pub effects: Vec<Effect>,
}

/// Start the queue title round once, when the host stops the queue or the
/// queue finishes (D-125). Each track's final editor gets one ask with a
/// short deadline before the reveal. A second call changes nothing.
pub fn start_queue_title_round(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<QueueTitleOutcome, EngineError> {
    let transaction = begin(db)?;
    let effects = start_queue_title_round_in(&transaction, event_id, now)?;
    commit(transaction)?;
    Ok(QueueTitleOutcome {
        asked: effects.len(),
        due_at: queue_title_deadline(db, event_id)?,
        effects,
    })
}

/// [`start_queue_title_round`] inside the caller's transaction. Returns the
/// asks that this call enqueued; an already open title round returns none.
pub(crate) fn start_queue_title_round_in(
    conn: &Connection,
    event_id: &str,
    now: i64,
) -> Result<Vec<Effect>, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if super::parse_settings(&event)?.mode != Mode::Queue {
        return Ok(Vec::new());
    }
    if queue_title_deadline_in(conn, event_id)?.is_some() {
        return Ok(Vec::new());
    }
    // D-126: a paused stop opens the same round now. The deal is 24 hours at
    // the judgement clock, so the resume shift gives the final editors a full
    // window after the resume.
    let clock = super::deadline_clock(conn, event_id, now)?;
    let due_at = clock + QUEUE_TITLE_WINDOW_SECS;
    MetaRepo::set(conn, &queue_title_key(event_id), &due_at.to_string())?;
    let stopped = super::queue_stopped_in(conn, event_id)?;
    let mut effects = Vec::new();
    for assignment in final_edits_in(conn, event_id)? {
        if TrackTitleRepo::get(conn, event_id, &assignment.track_code)?.is_some() {
            continue;
        }
        // A person who left or was removed gets no ask and cannot answer.
        let present = ParticipantRepo::get(conn, event_id, &assignment.participant_id)?
            .is_some_and(|participant| {
                !matches!(
                    participant.membership,
                    swap_core::Membership::Left | swap_core::Membership::Removed
                )
            });
        if !present {
            continue;
        }
        let turn = crate::copy::turn_name(conn, &assignment);
        let content = if event.state == EventState::Paused {
            crate::copy::queue_title_ask_paused(turn, stopped)
        } else {
            crate::copy::queue_title_ask(turn, due_at, stopped, false)
        };
        let effect = Effect::Prompt {
            user_id: assignment.participant_id.clone(),
            event_id: event_id.to_string(),
            content,
            action: Some(PromptAction::Title {
                track_code: assignment.id.clone(),
            }),
            file_ask: false,
        };
        enqueue_effect(conn, event_id, &effect, now)?;
        effects.push(effect);
    }
    AuditRepo::insert(
        conn,
        event_id,
        now,
        if stopped { "Host" } else { "worker" },
        "Queue title round opened",
        None,
        &serde_json::json!({
            "asked": effects.len(),
            "dueAt": due_at,
            "stopped": stopped,
        })
        .to_string(),
    )?;
    Ok(effects)
}

/// True when the person holds a submitted turn on the track but is not its
/// final editor. The Title answer can then say "not you", not "not yet".
pub fn holds_earlier_edit(
    db: &Db,
    event_id: &str,
    track_code: &str,
    user_id: &str,
) -> Result<bool, EngineError> {
    if is_final_editor(db, event_id, track_code, user_id)? {
        return Ok(false);
    }
    Ok(AssignmentRepo::list_for_event(db.conn(), event_id)?
        .iter()
        .any(|assignment| {
            assignment.track_code == track_code
                && assignment.participant_id == user_id
                && assignment.status == AssignmentStatus::Submitted
        }))
}

/// Map a title write error to the participant answer. D-125 separates "not
/// you" from "not yet" and keeps the queue truth.
pub fn title_error_text(error: &EngineError) -> String {
    match error {
        EngineError::EmptyTitle | EngineError::TitleTooLong => {
            "Use a title between 1 and 80 characters.".to_string()
        }
        EngineError::NotTitleHolder => {
            "Another person edits this track last, so only they can name it.".to_string()
        }
        EngineError::QueueTitlesNotOpen => {
            "The queue is still running. The last editor names each track when the queue stops or finishes."
                .to_string()
        }
        EngineError::TitleTrackChoice(_) => {
            "More than one track waits for a title from you. Run /swap title in the event server and pick one.".to_string()
        }
        EngineError::WrongEventState { .. } => "Titles are closed for this event now.".to_string(),
        _ => "The title was not saved. Try again or ask the host.".to_string(),
    }
}

pub fn add_track_comment(
    db: &Db,
    event_id: &str,
    track_code: &str,
    participant_id: &str,
    kind: &str,
    body: &str,
    now: i64,
) -> Result<TrackCommentRecord, EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(event.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "comment",
            state: event.state,
            expected: "active or paused",
        });
    }
    if !matches!(kind, "comment" | "questionnaire") {
        return Err(EngineError::InvalidCommentKind);
    }
    let body = body.trim();
    if body.is_empty() {
        return Err(EngineError::EmptyComment);
    }
    if body.chars().count() > 1_000 {
        return Err(EngineError::CommentTooLong);
    }
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "comment")?;
    let track = TrackRepo::get(&transaction, event_id, track_code)?
        .ok_or_else(|| EngineError::TrackNotFound(track_code.to_string()))?;
    // The host can add a note that belongs to the host. Any other author must
    // be a participant who touched the track.
    if participant_id != HOST_COMMENT_AUTHOR {
        ParticipantRepo::get(&transaction, event_id, participant_id)?
            .ok_or_else(|| EngineError::ParticipantNotFound(participant_id.to_string()))?;
        let contributed = track.owner_id == participant_id
            || AssignmentRepo::list_for_event(&transaction, event_id)?
                .iter()
                .any(|assignment| {
                    assignment.track_code == track_code
                        && assignment.participant_id == participant_id
                });
        if !contributed {
            return Err(EngineError::NotTrackContributor);
        }
    }
    let record = TrackCommentRecord {
        id: crate::ids::comment_id(event_id, track_code, participant_id, kind, body, now),
        event_id: event_id.to_string(),
        track_code: track_code.to_string(),
        participant_id: participant_id.to_string(),
        kind: kind.to_string(),
        body: body.to_string(),
        redacted_at: None,
        created_at: now,
    };
    TrackCommentRepo::insert(&transaction, &record)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        participant_id,
        "Track comment added",
        None,
        &serde_json::json!({ "trackCode": track_code, "kind": kind }).to_string(),
    )?;
    commit(transaction)?;
    Ok(record)
}

/// The longest participant note, in characters (D-117).
pub const NOTE_MAX_CHARS: usize = 300;

/// The comment id of the note of one turn: one note per submitted turn.
fn note_id(assignment_id: &str) -> String {
    format!(
        "n{}",
        &swap_files::sha256_hex(format!("msw-note-v1:{assignment_id}").as_bytes())[..16]
    )
}

/// The current note of one turn, or `None`. The note form starts with it.
pub fn turn_note(
    db: &Db,
    event_id: &str,
    user_id: &str,
    assignment_id: &str,
) -> Result<Option<String>, EngineError> {
    Ok(TrackCommentRepo::get(db.conn(), &note_id(assignment_id))?
        .filter(|note| {
            note.event_id == event_id
                && note.participant_id == user_id
                && note.redacted_at.is_none()
        })
        .map(|note| note.body))
}

/// Add, change, or clear the one optional note of a submitted turn (D-117).
/// The note shows at the reveal next to the person's edit; the author is the
/// person. An empty body clears the note. It can change until the reveal.
/// Returns the stored note, or `None` after a clear.
pub fn set_turn_note(
    db: &Db,
    event_id: &str,
    user_id: &str,
    assignment_id: &str,
    body: &str,
    now: i64,
) -> Result<Option<TrackCommentRecord>, EngineError> {
    let body = body.trim();
    if body.chars().count() > NOTE_MAX_CHARS {
        return Err(EngineError::NoteTooLong);
    }
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "note")?;
    let assignment = AssignmentRepo::get(&transaction, assignment_id)?
        .filter(|turn| turn.event_id == event_id && turn.participant_id == user_id)
        .ok_or(EngineError::NotAssignmentOwner)?;
    if assignment.status != AssignmentStatus::Submitted {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let id = note_id(&assignment.id);
    TrackCommentRepo::delete(&transaction, &id)?;
    let record = (!body.is_empty()).then(|| TrackCommentRecord {
        id: id.clone(),
        event_id: event_id.to_string(),
        track_code: assignment.track_code.clone(),
        participant_id: user_id.to_string(),
        kind: "note".to_string(),
        body: body.to_string(),
        redacted_at: None,
        created_at: now,
    });
    if let Some(record) = &record {
        TrackCommentRepo::insert(&transaction, record)?;
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Participant",
        if record.is_some() {
            "Turn note saved"
        } else {
            "Turn note cleared"
        },
        None,
        &serde_json::json!({ "trackCode": assignment.track_code, "assignmentId": assignment.id })
            .to_string(),
    )?;
    commit(transaction)?;
    Ok(record)
}

pub fn redact_track_comment(db: &Db, comment_id: &str, now: i64) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    let comment = TrackCommentRepo::get(&transaction, comment_id)?
        .ok_or_else(|| EngineError::CommentNotFound(comment_id.to_string()))?;
    open_event_in(&transaction, &comment.event_id, "redaction")?;
    if comment.redacted_at.is_some() {
        return Err(EngineError::CommentAlreadyRedacted);
    }
    if !TrackCommentRepo::redact(&transaction, comment_id, now)? {
        return Err(EngineError::CommentAlreadyRedacted);
    }
    AuditRepo::insert(
        &transaction,
        &comment.event_id,
        now,
        "Host",
        "Track comment redacted",
        None,
        &serde_json::json!({
            "trackCode": comment.track_code,
            "commentId": comment.id
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(())
}
