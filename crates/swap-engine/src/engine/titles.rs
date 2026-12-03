//! Track titles and notes.

use swap_core::{AssignmentStatus, EventState};
use swap_db::{
    AssignmentRepo, AuditRepo, Connection, Db, ParticipantRepo, PlanRepo, TrackCommentRecord,
    TrackCommentRepo, TrackRepo, TrackTitleRecord, TrackTitleRepo,
};

use super::{
    EngineError, HOST_COMMENT_AUTHOR, begin, commit, load_event, open_event_in,
    title_fallback_holder,
};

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
    let mut fallback = false;
    let mut final_holder: Option<String> = None;
    if actor_id != "host" {
        if TrackTitleRepo::get(&transaction, event_id, track_code)?.is_some() {
            return Err(EngineError::TitleAlreadySet);
        }
        let assignments = AssignmentRepo::list_for_event(&transaction, event_id)?;
        let final_round = PlanRepo::latest(&transaction, event_id)?
            .map(|plan| plan.rounds.saturating_sub(1))
            .ok_or(EngineError::NoPlan)?;
        final_holder = assignments
            .iter()
            .filter(|assignment| {
                assignment.track_code == track_code
                    && assignment.status == AssignmentStatus::Submitted
                    && assignment.round == final_round
            })
            .max_by_key(|assignment| assignment.round)
            .map(|assignment| assignment.participant_id.clone());
        let previous = assignments
            .iter()
            .filter(|assignment| {
                assignment.track_code == track_code
                    && assignment.status == AssignmentStatus::Submitted
                    && assignment.round < final_round
            })
            .max_by_key(|assignment| assignment.round)
            .map(|assignment| assignment.participant_id.as_str());
        match final_holder.as_deref() {
            Some(holder) if holder == actor_id => {}
            Some(_) if previous == Some(actor_id) => fallback = true,
            _ => return Err(EngineError::NotTitleHolder),
        }
    }
    let record = TrackTitleRecord {
        event_id: event_id.to_string(),
        track_code: track.code,
        title: title.to_string(),
        set_by: actor_id.to_string(),
        created_at: now,
    };
    TrackTitleRepo::upsert(&transaction, &record)?;
    let (action, detail) = if fallback {
        (
            "Track title fallback",
            serde_json::json!({
                "trackCode": track_code,
                "actor": actor_id,
                "finalHolder": final_holder,
                "fallback": true,
                "reason": if actor_id == "host" {
                    "The host named the track."
                } else {
                    "The person editing named the track."
                }
            }),
        )
    } else {
        (
            "Track title set",
            serde_json::json!({
                "trackCode": track_code,
                "actor": actor_id,
                "fallback": false,
                "reason": if actor_id == "host" {
                    "The host named the track."
                } else {
                    "The person editing named the track."
                }
            }),
        )
    };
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
    set_track_title_for_user_on_track(db, event_id, user_id, None, title, now)
}

/// Set a title for a track from an earlier round. The optional track code
/// lets a previous submitter name the track without a new plan version.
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
    let (waiting, holds_final) = titles_waiting(db, event_id, user_id)?;
    let mut waiting = waiting;
    let track_code = match waiting.len() {
        0 if holds_final => return Err(EngineError::TitleAlreadySet),
        0 => return Err(EngineError::NotTitleHolder),
        1 => waiting.remove(0),
        _ => return Err(EngineError::TitleTrackChoice(waiting)),
    };
    set_track_title(db, event_id, &track_code, title, user_id, now)
}

/// The tracks that wait for a title from this person, and whether the person
/// holds a submitted final edit. A track waits when the person holds its
/// final edit, or edited it before and its final edit is in.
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
    let final_round = PlanRepo::latest(conn, event_id)?
        .map(|plan| plan.rounds.saturating_sub(1))
        .ok_or(EngineError::NoPlan)?;
    let assignments = AssignmentRepo::list_for_event(conn, event_id)?;
    let submitted = |round_ok: &dyn Fn(u32) -> bool| {
        assignments
            .iter()
            .filter(|assignment| {
                assignment.participant_id == user_id
                    && assignment.status == AssignmentStatus::Submitted
                    && round_ok(assignment.round)
            })
            .map(|assignment| assignment.track_code.clone())
            .collect::<Vec<_>>()
    };
    let own = submitted(&|round| round == final_round);
    let mut waiting = Vec::new();
    for code in own
        .iter()
        .cloned()
        .chain(submitted(&|round| round < final_round))
    {
        let fallback = !own.contains(&code);
        let finished = assignments.iter().any(|assignment| {
            assignment.track_code == code
                && assignment.round == final_round
                && assignment.status == AssignmentStatus::Submitted
        });
        let may_name = !fallback
            || (finished
                && title_fallback_holder(conn, event_id, &code, final_round)?
                    .is_some_and(|(holder, _)| holder == user_id));
        if may_name
            && !waiting.contains(&code)
            && TrackTitleRepo::get(conn, event_id, &code)?.is_none()
        {
            waiting.push(code);
        }
    }
    Ok((waiting, !own.is_empty()))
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
