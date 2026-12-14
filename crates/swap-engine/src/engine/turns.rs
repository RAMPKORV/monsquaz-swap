//! Turns: claim, submit, rewind, skip, and offer expiry.

use swap_core::{AssignmentStatus, EventState, Membership, TrackState};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Connection, Db, DeadlineRepo, EventRepo,
    FileRecord, FileRepo, FillInChainRepo, HostDecisionRepo, ParticipantRepo,
    ProcessedAttachmentRepo, RoundRepo, SeenRepo, TrackRepo, TrackTitleRepo,
};
use swap_files::{BlobStore, PolicyOverrides};

use super::{
    EngineError, StoredVersion, apply_expiry_policy, begin, commit, deadline_clock, file_record,
    is_held, latest_file, load_event, move_track, open_event_in, outage_holds, parse_settings,
    require_open_event, require_track_format, sender_guard, store_facts,
};
use crate::delivery::{PendingDelivery, enqueue_effect, enqueue_pending};
use crate::effects::{Effect, PromptAction};
use crate::fill_in::is_fill_in_turn;
use crate::host_import::{HostImportOverride, ImportRule};
use crate::prepare::DeliveryPreparer;
use crate::settings::Mode;

#[derive(Debug, Clone)]
pub struct SubmitRequest<'a> {
    pub event_id: &'a str,
    pub user_id: &'a str,
    pub filename: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct SubmissionSource<'a> {
    pub message_id: &'a str,
    pub attachment_id: &'a str,
    /// The names that the message gave for its author: the Discord display
    /// name and the user name. The scrub guards them with the stored display
    /// name (D-108).
    pub sender_names: &'a [&'a str],
}

/// The result of a claim. The participant payload is typed: it can hold only
/// the claimant's own opaque track data (MSW-105).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimOutcome {
    pub payload: swap_core::anonymity::Participant<swap_core::ClaimPayload>,
    /// The edit deadline that the claim set.
    pub due_at: i64,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmitOutcome {
    pub version: u32,
    pub sha256: String,
    pub original_sha256: String,
    pub effects: Vec<Effect>,
}

/// The result of a rewind (D-053, MSW-111). The basis version is appended as
/// a new version, so no version is deleted or replaced in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindOutcome {
    pub basis_version: u32,
    pub discarded_version: Option<u32>,
    pub new_version: u32,
    /// The active holder who receives the new basis again, if any.
    pub holder_id: Option<String>,
    pub round: Option<u32>,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkipOutcome {
    pub status: AssignmentStatus,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpireOutcome {
    pub assignment_id: String,
    pub track_code: String,
}

pub fn claim(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    assignment_id: &str,
    user_id: &str,
    now: i64,
) -> Result<ClaimOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "claim")?;
    let settings = parse_settings(&event)?;
    let assignment = AssignmentRepo::get(db.conn(), assignment_id)?
        .ok_or_else(|| EngineError::AssignmentNotFound(assignment_id.to_string()))?;
    if assignment.participant_id != user_id {
        return Err(EngineError::NotAssignmentOwner);
    }
    if assignment.status != AssignmentStatus::Offered {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let due_at = assignment.due_at.ok_or(EngineError::OfferExpired)?;
    let claim_deadline_at = assignment.claim_deadline_at.unwrap_or(due_at);
    // D-126: a pause freezes the clock, so the claim window is judged at the
    // pause start and resumes with the stored deadline shift.
    let clock = deadline_clock(db.conn(), event_id, now)?;
    if clock > claim_deadline_at {
        return Err(EngineError::OfferExpired);
    }
    let chained = FillInChainRepo::active_for_assignment(db.conn(), &assignment.id)?.is_some();
    let next_due = if EventRepo::round_model(db.conn(), event_id)? == 1 {
        if is_fill_in_turn(event_id, &assignment) {
            if chained {
                // D-069: the edit window of a chain or host-list offer starts
                // at the claim.
                clock + settings.fill_in_window_secs
            } else {
                // The host set this due time. A claim keeps it, even when it
                // is before the round deadline (MSW-080).
                due_at
            }
        } else {
            // A planned offer has the shared round deadline.
            RoundRepo::get(db.conn(), event_id, assignment.round + 2)?
                .and_then(|round| round.deadline_at)
                .unwrap_or(clock + settings.round_window_secs)
                .max(due_at)
        }
    } else {
        clock + settings.round_window_secs
    };
    let current = latest_file(db, event_id, &assignment.track_code)?;
    // D-113: the file is named by the event, the turn, and the recipient.
    let turn = crate::copy::turn_name(db.conn(), &assignment);
    let recipient = ParticipantRepo::get(db.conn(), event_id, user_id)?
        .map(|person| person.display_name)
        .unwrap_or_default();
    let filename =
        crate::copy::delivered_file_name(&event.name, turn, &recipient, &current.extension);
    let caption = crate::delivery::track_file_caption(
        turn,
        next_due,
        event.state == swap_core::EventState::Paused,
    );
    let bytes = store.read(&current.sha256)?;
    let pending = PendingDelivery::File {
        user_id: user_id.to_string(),
        track_code: assignment.track_code.clone(),
        filename: filename.clone(),
        sha256: current.sha256.clone(),
        caption: caption.clone(),
    };

    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "claim")?;
    if !AssignmentRepo::claim(&transaction, assignment.id.as_str(), now, next_due, now)? {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    // R5 host M4: the offer ladder and the edit ladder share the reminder
    // marks. A claim starts the edit ladder with its own 50/80/95 steps, so a
    // reminder sent before the claim does not hide an edit reminder.
    DeadlineRepo::ensure(&transaction, &assignment.id)?;
    DeadlineRepo::reset_reminders(&transaction, &assignment.id)?;
    crate::fill_in_chain::on_claimed(&transaction, &assignment, now)?;
    SeenRepo::record(
        &transaction,
        event_id,
        &assignment.track_code,
        user_id,
        &assignment.id,
        "claim",
        now,
    )?;
    move_track(
        &transaction,
        event_id,
        &assignment.track_code,
        TrackState::InCustody,
    )?;
    enqueue_pending(&transaction, event_id, &pending, now)?;
    // M1: each claim queues a new track card in the same transaction, so a
    // crash cannot lose it. The worker retires the older card once.
    crate::delivery::enqueue_turn_card(&transaction, event_id, user_id, now)?;
    commit(transaction)?;

    let effects = vec![Effect::TrackFile {
        user_id: user_id.to_string(),
        track_code: assignment.track_code.clone(),
        filename: filename.clone(),
        bytes,
        caption,
    }];

    Ok(ClaimOutcome {
        payload: swap_core::anonymity::Participant::of(swap_core::ClaimPayload {
            assignment_id: assignment.id,
            track_code: assignment.track_code,
            filename,
        }),
        due_at: next_due,
        effects,
    })
}

pub fn submit(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    submit_inner(db, store, preparer, request, Intake::Participant, None, now)
}

/// The host adds a file for a participant who cannot send it through Discord
/// (MSW-201). Intake, the seen ledger, and the track move match a participant
/// upload. A late add counts and marks the turn; the deadline still stands.
pub fn submit_for_participant(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    submit_inner(db, store, preparer, request, Intake::Host, None, now)
}

/// The host imports a file that the policy refuses, with an explicit override
/// (MSW-118). Without an override the file passes policy or is refused with the
/// named rule. The override is not remembered: the next file runs policy again.
/// A corrupt file is refused even with an override.
pub fn import_for_participant(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    over: Option<&HostImportOverride>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    submit_inner(
        db,
        store,
        preparer,
        request,
        Intake::HostImport(over),
        None,
        now,
    )
}

pub fn submit_attachment(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    source: SubmissionSource<'_>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    submit_inner(
        db,
        store,
        preparer,
        request,
        Intake::Participant,
        Some(source),
        now,
    )
}

/// Who sends the file. The participant path and the host path share the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Submitter {
    Participant,
    Host,
}

/// The intake path. A host import runs the policy and can carry one explicit
/// override (MSW-118); a plain host add runs the same policy without one.
#[derive(Debug, Clone, Copy)]
enum Intake<'a> {
    Participant,
    Host,
    HostImport(Option<&'a HostImportOverride>),
}

impl<'a> Intake<'a> {
    fn submitter(&self) -> Submitter {
        match self {
            Self::Participant => Submitter::Participant,
            Self::Host | Self::HostImport(_) => Submitter::Host,
        }
    }

    fn import(&self) -> Option<Option<&'a HostImportOverride>> {
        match self {
            Self::HostImport(over) => Some(*over),
            Self::Participant | Self::Host => None,
        }
    }
}

fn submit_inner(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    intake: Intake<'_>,
    source: Option<SubmissionSource<'_>>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    let submitter = intake.submitter();
    let import = intake.import();
    let event = load_event(db, request.event_id)?;
    require_open_event(&event, "submission")?;
    let settings = parse_settings(&event)?;
    let assignment =
        AssignmentRepo::latest_for_participant(db.conn(), request.event_id, request.user_id)?
            .ok_or(EngineError::NoActiveAssignment)?;
    if !matches!(
        assignment.status,
        AssignmentStatus::Claimed | AssignmentStatus::Overdue | AssignmentStatus::Submitted
    ) {
        return Err(EngineError::NoActiveAssignment);
    }
    // D-121 amendment (R3 M1): a submitted turn takes a newer file only
    // while its track waits. The next holder edits the stored version.
    if assignment.status == AssignmentStatus::Submitted
        && AssignmentRepo::has_later_turn(
            db.conn(),
            request.event_id,
            &assignment.track_code,
            assignment.round,
        )?
    {
        return Err(EngineError::TurnMovedOn(crate::copy::turn_name(
            db.conn(),
            &assignment,
        )));
    }
    // Judge lateness by the time the participant sent the file. The bot can
    // read a file after the deadline when it was offline. D-126: while the
    // event is paused the clock is frozen, so a file that arrives during the
    // pause is judged at the pause start.
    let clock = deadline_clock(db.conn(), request.event_id, now)?;
    let source_sent_ms = source
        .as_ref()
        .and_then(|source| crate::inbound::message_sent_at_ms(source.message_id));
    let source_order = source
        .as_ref()
        .and_then(|source| crate::inbound::message_order_id(source.message_id));
    let sent_at = source_sent_ms
        .map(|sent_at| sent_at / 1_000)
        .map_or(now, |sent_at| sent_at.min(now))
        .min(clock);
    // A deadline is soft: a late file still counts while the overdue decision
    // is open (the host has not decided or chose to keep waiting) or while an
    // outage holds the deadline (D-054). A host add is accepted after the
    // deadline; the turn is marked late instead (MSW-201). R5 participant S7:
    // the same clock-skew tolerance as the claim cutoff, so a file sent on
    // time is not marked late by a few minutes of host clock drift.
    let past_deadline = EventRepo::round_model(db.conn(), request.event_id)? == 1
        && assignment
            .due_at
            .is_some_and(|due_at| sent_at > due_at + crate::clock::CLOCK_SKEW_SECS);
    // A claimed turn past its deadline has no host decision yet: the worker
    // opens it on its next tick. A file in that gap counts (R1 M6). Only a
    // turn whose decision the host closed refuses a late file.
    if past_deadline
        && assignment.status != AssignmentStatus::Claimed
        && HostDecisionRepo::open_for_assignment(db.conn(), &assignment.id, "overdue")?.is_none()
        && !is_held(
            &outage_holds(db.conn(), request.event_id)?,
            assignment.due_at,
        )
        && submitter == Submitter::Participant
    {
        return Err(EngineError::DeadlinePassed);
    }
    // A turn that is already submitted was resolved; a later host add is a
    // correction, not a late turn.
    let resolved = assignment.status == AssignmentStatus::Submitted;
    let late_by_host = submitter == Submitter::Host && past_deadline && !resolved;
    let current = latest_file(db, request.event_id, &assignment.track_code)?;
    if submitter == Submitter::Host {
        let digest = swap_files::sha256_hex(request.bytes);
        let same = current
            .original_sha256
            .as_deref()
            .map_or(current.sha256.as_str(), |original| original)
            == digest;
        if same {
            return Err(EngineError::DuplicateFile);
        }
    }
    // The host import path runs the policy first and verifies the override
    // against the rule that the file actually breaks (MSW-118). A normal path
    // keeps the plain intake.
    let mut overrides = PolicyOverrides::default();
    let mut applied: Option<HostImportOverride> = None;
    if let Some(over) = import {
        let refusal = crate::host_import::evaluate(
            db,
            store,
            &settings,
            request.event_id,
            request.filename,
            request.bytes,
            &current.extension,
        )?;
        match (over, refusal) {
            (None, Some(refusal)) => {
                return Err(EngineError::HostImportRefused {
                    rule: refusal.rule.as_str(),
                    detail: refusal.detail,
                });
            }
            (Some(_), None) => return Err(EngineError::HostImportNotNeeded),
            (Some(over), Some(refusal)) if over.rule != refusal.rule => {
                return Err(EngineError::HostImportRuleMismatch {
                    named: over.rule.as_str(),
                    actual: refusal.rule.as_str(),
                });
            }
            (Some(over), Some(_)) => {
                applied = Some(*over);
                match over.rule {
                    ImportRule::SizeCap => overrides.size_cap = true,
                    ImportRule::Format => overrides.format = true,
                    ImportRule::PackCheck => {}
                }
            }
            (None, None) => {}
        }
    } else {
        require_track_format(&settings, request.filename)?;
    }
    let validated =
        settings
            .file_policy()
            .validate_with(request.filename, request.bytes, overrides)?;
    if validated.extension != current.extension && !overrides.format {
        return Err(EngineError::FormatChange {
            current: current.extension,
            submitted: validated.extension,
        });
    }

    let guard = sender_guard(
        db.conn(),
        request.event_id,
        request.user_id,
        source.map_or(&[][..], |source| source.sender_names),
    )?;
    let prepared = preparer.prepare(request.bytes, validated.kind, &validated.extension, &guard)?;
    let original_blob = store.store(request.bytes)?;
    let delivery_blob = if prepared.delivery == request.bytes {
        original_blob.clone()
    } else {
        store.store(&prepared.delivery)?
    };
    store_facts(db, request.event_id, &delivery_blob, &prepared, now)?;
    let version = FileRepo::next_version(db.conn(), request.event_id, &assignment.track_code)?;
    let file = file_record(
        request.event_id,
        &assignment.track_code,
        version,
        request.user_id,
        &validated,
        StoredVersion {
            delivery: &delivery_blob,
            original: &original_blob,
            prepared: &prepared,
        },
        now,
    );
    let late = assignment
        .due_at
        .is_some_and(|due_at| sent_at > due_at + crate::clock::CLOCK_SKEW_SECS);
    let mut file = file;
    file.source = match (submitter, applied) {
        (Submitter::Participant, _) => "participant".to_string(),
        // The chain marks an overridden import, so the reveal and the
        // keepsakes can say that the host imported it (MSW-118).
        (Submitter::Host, Some(_)) => "host_import".to_string(),
        (Submitter::Host, None) => "host".to_string(),
    };
    // The host add does not use "late": the host acts after the deadline on
    // purpose. The copy names a newer-file window only before the deadline.
    // A submitted turn is not shifted on resume, so the receipt names the
    // stored deadline as fixed while the event is paused (D-126, R11).
    let turn = crate::copy::turn_name(db.conn(), &assignment);
    let paused = event.state == EventState::Paused;
    let receipt_due = assignment.due_at;
    let receipt_content = match submitter {
        Submitter::Participant => {
            crate::delivery::receipt_content(turn, resolved, receipt_due, late, paused)
        }
        Submitter::Host => crate::delivery::host_added_file(turn, receipt_due, clock, paused),
    };
    // D-122: a receipt that names a newer-file window is a file ask, so its
    // thread copy carries the @mention line.
    let receipt_file_ask = match submitter {
        Submitter::Participant => !late && receipt_due.is_some(),
        Submitter::Host => receipt_due.is_some_and(|due| due > clock),
    };
    let receipt = Effect::Dm {
        user_id: request.user_id.to_string(),
        content: receipt_content,
        file_ask: receipt_file_ask,
    };
    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, request.event_id)?
        .ok_or_else(|| EngineError::EventNotFound(request.event_id.to_string()))?;
    if !matches!(current.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "submission",
            state: current.state,
            expected: "active or paused",
        });
    }
    // A wave can move the track while the file is prepared.
    if resolved
        && AssignmentRepo::has_later_turn(
            &transaction,
            request.event_id,
            &assignment.track_code,
            assignment.round,
        )?
    {
        return Err(EngineError::TurnMovedOn(crate::copy::turn_name(
            &transaction,
            &assignment,
        )));
    }
    // R11: a host add can commit while the file is prepared. Re-check the
    // source under the write lock, so an older attachment cannot replace it.
    if crate::inbound::source_is_older_in(
        &transaction,
        request.event_id,
        &assignment.track_code,
        source_order,
    )? {
        return Err(EngineError::StaleFile);
    }
    FileRepo::insert(&transaction, &file)?;
    // The file order guard reads this time for every insert path, so a host
    // correction or a rewind also blocks an older participant message (R9-6).
    crate::inbound::remember_file_source(
        &transaction,
        request.event_id,
        &assignment.track_code,
        match source_order {
            Some(order) => order,
            None => crate::inbound::host_file_source(&transaction, now)?,
        },
    )?;
    if !AssignmentRepo::submit(&transaction, &assignment.id, now, now, late_by_host)? {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    // D-123: a late participant file counts; the host sees the turn marked
    // late. A newer file for a turn that was on time does not mark it.
    if submitter == Submitter::Participant && late && !resolved {
        AssignmentRepo::mark_late(&transaction, &assignment.id)?;
    }
    SeenRepo::record(
        &transaction,
        request.event_id,
        &assignment.track_code,
        request.user_id,
        &assignment.id,
        "submit",
        now,
    )?;
    for kind in ["extension", "overdue"] {
        if let Some(open) =
            HostDecisionRepo::open_for_assignment(&transaction, &assignment.id, kind)?
        {
            HostDecisionRepo::close(
                &transaction,
                &open.id,
                "addressed",
                now,
                match submitter {
                    Submitter::Participant => "a submission arrived",
                    Submitter::Host => "the host added a file",
                },
            )?;
        }
    }
    if submitter == Submitter::Host {
        // The audit names the person and the track, never a path or a token.
        let name = ParticipantRepo::get(&transaction, request.event_id, request.user_id)?
            .map(|person| person.display_name)
            .unwrap_or_else(|| "a participant".to_string());
        let subject = format!(
            "{} · {}",
            name,
            crate::copy::track_label(&transaction, request.event_id, &assignment.track_code)
        );
        match applied {
            // MSW-118: the audit records who, what, which rule, the size and
            // type, and why. The reason is the host's typed choice.
            Some(over) => {
                AuditRepo::insert(
                    &transaction,
                    request.event_id,
                    now,
                    "Host",
                    "File imported by host with override",
                    Some(&subject),
                    &serde_json::json!({
                        "userId": request.user_id,
                        "trackCode": assignment.track_code,
                        "rule": over.rule.as_str(),
                        "reason": over.reason.as_str(),
                        "size": validated.size,
                        "extension": validated.extension,
                        "late": late_by_host,
                    })
                    .to_string(),
                )?;
            }
            None => {
                AuditRepo::insert(
                    &transaction,
                    request.event_id,
                    now,
                    "Host",
                    "File added by host",
                    Some(&subject),
                    &serde_json::json!({
                        "userId": request.user_id,
                        "trackCode": assignment.track_code,
                        "late": late_by_host,
                    })
                    .to_string(),
                )?;
            }
        }
    }
    move_track(
        &transaction,
        request.event_id,
        &assignment.track_code,
        TrackState::Submitted,
    )?;
    if let Some(source) = source
        && !ProcessedAttachmentRepo::mark(
            &transaction,
            request.user_id,
            source.message_id,
            source.attachment_id,
            now,
        )?
    {
        return Err(EngineError::AttachmentAlreadyProcessed);
    }
    // D-113 item 4: the seed owner gets no progress DM before the reveal.
    // The receipt carries the sealed track token, so a restore check can
    // read the submission back without a code in the text (D-090, D-113).
    enqueue_receipt(
        &transaction,
        request.event_id,
        &receipt,
        crate::restore_recovery::Evidence::Submitted,
        &assignment.track_code,
        // D-117: one optional note per submitted turn, shown at the reveal.
        crate::delivery::note_button(request.event_id, &assignment.id),
        // R3 S3: one receipt per stored version, whatever its text.
        &format!("receipt:{}:v{version}", assignment.id),
        now,
    )?;
    // D-124/D-125: only the final editor is asked to name the track before
    // the reveal. In queue mode the ask opens when the queue stops or ends;
    // a later submission in that window is asked at once.
    let title_request = if assignment.status != AssignmentStatus::Submitted
        && TrackTitleRepo::get(&transaction, request.event_id, &assignment.track_code)?.is_none()
        && super::titles::is_final_editor_in(
            &transaction,
            request.event_id,
            &assignment.track_code,
            request.user_id,
        )?
        && super::titles::title_open_in(&transaction, request.event_id)?
    {
        let content = if settings.mode == crate::settings::Mode::Queue {
            let due_at = super::titles::queue_title_deadline_in(&transaction, request.event_id)?
                .unwrap_or(clock + super::titles::QUEUE_TITLE_WINDOW_SECS);
            let stopped = super::queue_stopped_in(&transaction, request.event_id)?;
            if event.state == EventState::Paused {
                crate::copy::queue_title_ask_paused(turn, stopped)
            } else {
                let passed = clock > due_at;
                crate::copy::queue_title_ask(turn, due_at, stopped, passed)
            }
        } else {
            format!(
                "Your edit is the last one on {}. Press Name the track to give it a title.",
                turn.your()
            )
        };
        Some(Effect::Prompt {
            user_id: request.user_id.to_string(),
            event_id: request.event_id.to_string(),
            content,
            action: Some(PromptAction::Title {
                track_code: assignment.id.clone(),
            }),
            file_ask: false,
        })
    } else {
        None
    };
    if let Some(effect) = &title_request {
        enqueue_effect(&transaction, request.event_id, effect, now)?;
    }
    commit(transaction)?;

    let mut effects = vec![receipt];
    if let Some(effect) = title_request {
        effects.push(effect);
    }
    Ok(SubmitOutcome {
        version,
        sha256: delivery_blob.sha256,
        original_sha256: original_blob.sha256,
        effects,
    })
}

/// Rewind the main line of a track to an earlier good version (D-053,
/// MSW-111).
///
/// The old version is never deleted. The host marks it as wrong basis, and
/// the engine appends a new version that copies the chosen basis. The
/// discarded version stays in the chain as credited extra material (a
/// B-side). The track keeps its round, its plan cell, and every seen pair.
///
/// An active holder keeps the same turn, status, and deadline. The holder
/// receives the new basis again plus the orphaned version as optional extra
/// material. The holder is not forced to claim again or to start over. When
/// the turn is already resolved, the next planned person receives the new
/// basis when the round opens.
pub fn rewind_track(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    track_code: &str,
    basis_version: u32,
    reason: &str,
    now: i64,
) -> Result<RewindOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "rewind")?;
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(EngineError::RewindReasonEmpty);
    }
    TrackRepo::get(db.conn(), event_id, track_code)?
        .ok_or_else(|| EngineError::TrackNotFound(track_code.to_string()))?;
    let files = FileRepo::list_live_for_track(db.conn(), event_id, track_code)?;
    let current = files
        .last()
        .ok_or_else(|| EngineError::NoFile(track_code.to_string()))?;
    if current.version == basis_version {
        return Err(EngineError::RewindSameBasis);
    }
    let basis = files
        .iter()
        .find(|file| file.version == basis_version && !file.extra_material)
        .ok_or_else(|| EngineError::RewindVersionNotFound {
            track: track_code.to_string(),
            version: basis_version,
        })?;
    let assignment = AssignmentRepo::list_active(db.conn(), event_id)?
        .into_iter()
        .find(|assignment| assignment.track_code == track_code);
    let holding = assignment.as_ref().filter(|assignment| {
        matches!(
            assignment.status,
            AssignmentStatus::Claimed | AssignmentStatus::Overdue
        )
    });
    let round = assignment.as_ref().map(|assignment| assignment.round);

    let mut effects = Vec::new();
    let mut basis_pending = None;
    if let Some(holder) = holding {
        let due = holder.due_at;
        let turn = crate::copy::turn_name(db.conn(), holder);
        let recipient = ParticipantRepo::get(db.conn(), event_id, &holder.participant_id)?
            .map(|person| person.display_name)
            .unwrap_or_default();
        let filename =
            crate::copy::delivered_file_name(&event.name, turn, &recipient, &basis.extension);
        let caption = match due {
            Some(due) => format!(
                "{}: the host set a new starting file. Your deadline stays <t:{due}:f>.",
                turn.your_start()
            ),
            None => format!("{}: the host set a new starting file.", turn.your_start()),
        };
        let basis_file = PendingDelivery::File {
            user_id: holder.participant_id.clone(),
            track_code: track_code.to_string(),
            filename: filename.clone(),
            sha256: basis.sha256.clone(),
            caption: caption.clone(),
        };
        let basis_bytes = store.read(&basis.sha256)?;
        effects.push(Effect::TrackFile {
            user_id: holder.participant_id.clone(),
            track_code: track_code.to_string(),
            filename,
            bytes: basis_bytes,
            caption,
        });
        // The orphan is the file that this holder already has from the same
        // turn. It is optional extra material, so it does not need a second
        // outbox row: the holder never loses the file.
        let orphan_caption = format!(
            "{}: your earlier version is kept as extra material. Use it as a reference or ignore it.",
            turn.your_start()
        );
        let orphan_bytes = store.read(&current.sha256)?;
        effects.push(Effect::TrackFile {
            user_id: holder.participant_id.clone(),
            track_code: track_code.to_string(),
            filename: crate::copy::delivered_file_name(
                &format!("{}-extra", event.name),
                turn,
                &recipient,
                &current.extension,
            ),
            bytes: orphan_bytes,
            caption: orphan_caption,
        });
        basis_pending = Some(basis_file);
    }

    let transaction = begin(db)?;
    let current_event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    require_open_event(&current_event, "rewind")?;
    if !FileRepo::mark_extra(&transaction, event_id, track_code, current.version)? {
        return Err(EngineError::NoFile(track_code.to_string()));
    }
    let new_version = FileRepo::next_version(&transaction, event_id, track_code)?;
    let rewind_file = FileRecord {
        id: format!("{event_id}:{track_code}:{new_version}"),
        event_id: event_id.to_string(),
        track_code: track_code.to_string(),
        version: new_version,
        holder_id: basis.holder_id.clone(),
        sha256: basis.sha256.clone(),
        size: basis.size,
        extension: basis.extension.clone(),
        storage_path: basis.storage_path.clone(),
        original_sha256: basis.original_sha256.clone(),
        original_storage_path: basis.original_storage_path.clone(),
        audio_verified: basis.audio_verified,
        scrub_summary_json: basis.scrub_summary_json.clone(),
        created_at: now,
        source: "rewind".to_string(),
        basis_version: Some(basis.version),
        extra_material: false,
    };
    FileRepo::insert(&transaction, &rewind_file)?;
    crate::inbound::remember_file_source(
        &transaction,
        event_id,
        track_code,
        crate::inbound::host_file_source(&transaction, now)?,
    )?;
    if let Some(pending) = &basis_pending {
        enqueue_pending(&transaction, event_id, pending, now)?;
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Track rewound",
        Some(&crate::copy::track_label(
            &transaction,
            event_id,
            track_code,
        )),
        &serde_json::json!({
            "trackCode": track_code,
            "basisVersion": basis.version,
            "discardedVersion": current.version,
            "newVersion": new_version,
            "round": round,
            "holderId": holding.map(|holder| holder.participant_id.clone()),
            "reason": reason,
        })
        .to_string(),
    )?;
    commit(transaction)?;

    Ok(RewindOutcome {
        basis_version: basis.version,
        discarded_version: Some(current.version),
        new_version,
        holder_id: holding.map(|holder| holder.participant_id.clone()),
        round,
        effects,
    })
}

/// Queue a receipt DM with the sealed token of its track (D-090, D-113).
/// `intent` is its outbox key (R3 S3).
#[allow(clippy::too_many_arguments)]
fn enqueue_receipt(
    conn: &Connection,
    event_id: &str,
    receipt: &Effect,
    kind: crate::restore_recovery::Evidence,
    track_code: &str,
    extra: Vec<swap_discord::Button>,
    intent: &str,
    now: i64,
) -> Result<(), EngineError> {
    match receipt {
        Effect::Dm {
            user_id,
            content,
            file_ask,
        } => {
            crate::delivery::enqueue_evidence_dm(
                conn,
                event_id,
                user_id,
                content,
                *file_ask,
                kind,
                track_code,
                extra,
                Some(intent),
                now,
            )?;
        }
        other => {
            enqueue_effect(conn, event_id, other, now)?;
        }
    }
    Ok(())
}

/// The DM when an offer expires and the participant has nothing to do.
pub(crate) fn expired_offer_text(stopped: bool) -> String {
    if stopped {
        "Your offer expired. The queue is stopped, so the track stays out and no more offers come. Nothing to do."
            .to_string()
    } else {
        "Your offer expired. Nothing to do. Your next offer arrives here if there is one."
            .to_string()
    }
}

pub fn skip(db: &Db, event_id: &str, user_id: &str, now: i64) -> Result<SkipOutcome, EngineError> {
    skip_turn(db, event_id, user_id, None, now)
}

/// Skip one turn. A button names its turn, so a newer offer never takes the
/// skip that an old card asked for (R1 S8). The status is checked again inside
/// the transaction.
pub fn skip_turn(
    db: &Db,
    event_id: &str,
    user_id: &str,
    assignment_id: Option<&str>,
    now: i64,
) -> Result<SkipOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "skip")?;
    let assignment = match assignment_id {
        Some(id) => AssignmentRepo::get(db.conn(), id)?
            .filter(|turn| turn.event_id == event_id && turn.participant_id == user_id),
        None => AssignmentRepo::latest_for_participant(db.conn(), event_id, user_id)?,
    }
    .ok_or(EngineError::NoActiveAssignment)?;
    if !matches!(
        assignment.status,
        AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
    ) {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }

    let settings = parse_settings(&event)?;
    let next_offer = match ParticipantRepo::get(db.conn(), event_id, user_id)? {
        Some(participant) if participant.membership == Membership::Active => {
            match settings
                .queue_claims_per_participant
                .filter(|_| settings.mode == Mode::Queue)
            {
                Some(cap) => {
                    let claims = SeenRepo::list_for_event(db.conn(), event_id)?
                        .iter()
                        .filter(|pair| pair.participant_id == user_id)
                        .count();
                    claims < cap as usize
                }
                None => true,
            }
        }
        _ => false,
    };
    let receipt = Effect::Dm {
        user_id: user_id.to_string(),
        content: crate::delivery::skip_receipt(
            crate::copy::turn_name(db.conn(), &assignment),
            assignment.status != AssignmentStatus::Offered,
            next_offer,
            settings.mode == Mode::Queue && super::queue::queue_stopped_in(db.conn(), event_id)?,
        ),
        file_ask: false,
    };
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "skip")?;
    let current = AssignmentRepo::get(&transaction, &assignment.id)?
        .ok_or(EngineError::NoActiveAssignment)?;
    if current.status != assignment.status {
        return Err(EngineError::WrongAssignmentState(current.status));
    }
    enqueue_receipt(
        &transaction,
        event_id,
        &receipt,
        crate::restore_recovery::Evidence::Skipped,
        &assignment.track_code,
        Vec::new(),
        &format!("skip:{}", assignment.id),
        now,
    )?;
    let status = skip_in(&transaction, &assignment, "the participant skipped", now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Participant",
        "Participant skipped",
        Some(&assignment.track_code),
        &serde_json::json!({
            "trackCode": assignment.track_code,
            "participantId": assignment.participant_id,
            "status": format!("{status:?}"),
            "reason": "The participant skipped the turn.",
        })
        .to_string(),
    )?;
    commit(transaction)?;

    let effects = vec![receipt];
    Ok(SkipOutcome { status, effects })
}

/// The host skips a turn for a participant who cannot use Discord. The audit
/// names the host; the participant gets one receipt that says so.
pub fn skip_for_participant(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<SkipOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "skip")?;
    let assignment = AssignmentRepo::latest_for_participant(db.conn(), event_id, user_id)?
        .ok_or(EngineError::NoActiveAssignment)?;
    if !matches!(
        assignment.status,
        AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
    ) {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let settings = parse_settings(&event)?;
    let next_offer = match ParticipantRepo::get(db.conn(), event_id, user_id)? {
        Some(participant) if participant.membership == Membership::Active => {
            match settings
                .queue_claims_per_participant
                .filter(|_| settings.mode == Mode::Queue)
            {
                Some(cap) => {
                    let claims = SeenRepo::list_for_event(db.conn(), event_id)?
                        .iter()
                        .filter(|pair| pair.participant_id == user_id)
                        .count();
                    claims < cap as usize
                }
                None => true,
            }
        }
        _ => false,
    };
    let receipt = Effect::Dm {
        user_id: user_id.to_string(),
        content: format!(
            "The host did this for you. {}",
            crate::delivery::skip_receipt(
                crate::copy::turn_name(db.conn(), &assignment),
                assignment.status != AssignmentStatus::Offered,
                next_offer,
                settings.mode == Mode::Queue
                    && super::queue::queue_stopped_in(db.conn(), event_id)?,
            )
        ),
        file_ask: false,
    };
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "skip")?;
    enqueue_receipt(
        &transaction,
        event_id,
        &receipt,
        crate::restore_recovery::Evidence::Skipped,
        &assignment.track_code,
        Vec::new(),
        &format!("skip:{}", assignment.id),
        now,
    )?;
    let status = skip_in(&transaction, &assignment, "the host skipped the turn", now)?;
    let name = ParticipantRepo::get(&transaction, event_id, user_id)?
        .map(|participant| participant.display_name)
        .unwrap_or_else(|| user_id.to_string());
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Turn skipped for participant",
        Some(&name),
        &serde_json::json!({
            "trackCode": assignment.track_code,
            "participantId": user_id,
            "status": format!("{status:?}"),
            "onBehalf": true,
            "reason": "The host skipped the turn for the participant.",
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(SkipOutcome {
        status,
        effects: vec![receipt],
    })
}

/// Skip one active assignment inside the caller's transaction. An offer that
/// is not claimed is not seen. A claimed or overdue track is seen, with the
/// assignment id. The track awaits its next handoff unchanged, and the fill-in
/// flow starts for the stranded slot. A skip and a leave (D-051) share this.
pub(crate) fn skip_in(
    conn: &Connection,
    assignment: &AssignmentRecord,
    reason: &str,
    now: i64,
) -> Result<AssignmentStatus, EngineError> {
    let (status, seen_reason) = match assignment.status {
        AssignmentStatus::Offered => (AssignmentStatus::SkippedBeforeClaim, None),
        AssignmentStatus::Claimed | AssignmentStatus::Overdue => (
            AssignmentStatus::SkippedAfterClaim,
            Some("skip_after_claim"),
        ),
        other => return Err(EngineError::WrongAssignmentState(other)),
    };
    let event_id = assignment.event_id.as_str();
    for kind in ["extension", "overdue"] {
        if let Some(open) = HostDecisionRepo::open_for_assignment(conn, &assignment.id, kind)? {
            HostDecisionRepo::close(conn, &open.id, "addressed", now, reason)?;
        }
    }
    AssignmentRepo::update_status(conn, &assignment.id, status, now)?;
    if let Some(seen_reason) = seen_reason {
        SeenRepo::record(
            conn,
            event_id,
            &assignment.track_code,
            &assignment.participant_id,
            &assignment.id,
            seen_reason,
            now,
        )?;
    }
    move_track(
        conn,
        event_id,
        &assignment.track_code,
        TrackState::AwaitingHandoff,
    )?;
    crate::fill_in_chain::on_slot_stranded(conn, assignment, now)?;
    Ok(status)
}

pub fn expire_offer(
    db: &Db,
    event_id: &str,
    assignment_id: &str,
    now: i64,
) -> Result<ExpireOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "offer expiry")?;
    let assignment = AssignmentRepo::get(db.conn(), assignment_id)?
        .ok_or_else(|| EngineError::AssignmentNotFound(assignment_id.to_string()))?;
    if assignment.status != AssignmentStatus::Offered {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let claim_deadline_at = assignment
        .claim_deadline_at
        .or(assignment.due_at)
        .ok_or(EngineError::OfferExpired)?;
    if now < claim_deadline_at {
        return Err(EngineError::OfferNotDue);
    }

    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "offer expiry")?;
    AssignmentRepo::update_status(&transaction, &assignment.id, AssignmentStatus::Expired, now)?;
    move_track(
        &transaction,
        event_id,
        &assignment.track_code,
        TrackState::AwaitingHandoff,
    )?;
    let settings = parse_settings(&event)?;
    apply_expiry_policy(&transaction, &assignment, &settings, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "worker",
        "Offer expired",
        None,
        &serde_json::json!({
            "assignmentId": assignment.id,
            "trackCode": assignment.track_code,
            "participantId": assignment.participant_id,
        })
        .to_string(),
    )?;
    crate::fill_in_chain::on_slot_stranded(&transaction, &assignment, now)?;
    commit(transaction)?;

    Ok(ExpireOutcome {
        assignment_id: assignment.id,
        track_code: assignment.track_code,
    })
}
