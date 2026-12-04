//! Joins and seeds: the seed round, join by seed, host-added people, and late seeds.

use swap_core::{EventState, Membership, Readiness, Role, RoundKind, RoundStatus, TrackState};
use swap_db::{
    AssignmentRepo, AuditRepo, Connection, Db, EventRepo, EventRoundRecord, FileRecord, FileRepo,
    LateSeedRecord, LateSeedRepo, PackRepo, ParticipantRecord, ParticipantRepo, PlanRepo,
    RoundRepo, TrackRecord, TrackRepo,
};
use swap_files::{BlobStore, NameGuard};

use super::{
    EngineError, StoredVersion, begin, begin_transition, commit, deadline_clock, event_pack,
    file_record, load_event, pack_caption, parse_settings, paused_signup_in, require_actor,
    require_state, require_track_format, store_facts, unique_track_code, with_actor,
};
use crate::delivery::{PendingDelivery, enqueue_effect, enqueue_pending};
use crate::effects::Effect;
use crate::prepare::DeliveryPreparer;
use crate::settings::{Mode, format_phrase};
use crate::status_post;

#[derive(Debug, Clone)]
pub struct JoinRequest<'a> {
    pub event_id: &'a str,
    pub user_id: &'a str,
    pub display_name: &'a str,
    pub timezone: &'a str,
    pub max_handoffs: u32,
    pub filename: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinOutcome {
    pub track_code: String,
    pub sha256: String,
    pub original_sha256: String,
    pub effects: Vec<Effect>,
    pub held: bool,
    pub late_seed_id: Option<String>,
    pub replaced: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedOpenOutcome {
    pub deadline_at: i64,
    pub pack_id: Option<String>,
    pub effects: Vec<Effect>,
}

/// Open Round 1, the seed round. The host must upload the required pack and
/// set the seed deadline before this action. The event moves from Draft to
/// Signup.
pub fn open_seed_round(
    db: &Db,
    event_id: &str,
    deadline_at: i64,
    channel_id: Option<&str>,
    now: i64,
) -> Result<SeedOpenOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    let action = first_step_action(&settings, "open Round 1", "open joining");
    require_state(&event, EventState::Draft, action, "draft")?;
    if deadline_at <= now {
        return Err(EngineError::SeedRoundNotOpen);
    }
    let pack = event_pack(db.conn(), event_id)?;

    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::Draft {
        return Err(EngineError::WrongEventState {
            action,
            state: current.state,
            expected: "draft",
        });
    }
    if let Some(existing) = RoundRepo::get(&transaction, event_id, 1)?
        && existing.status == RoundStatus::Open
    {
        return Err(EngineError::SeedRoundNotOpen);
    }
    RoundRepo::insert(
        &transaction,
        &EventRoundRecord {
            event_id: event_id.to_string(),
            round_no: 1,
            kind: RoundKind::Seed,
            status: RoundStatus::Open,
            opened_at: Some(now),
            closed_at: None,
            deadline_at: Some(deadline_at),
            original_deadline_at: Some(deadline_at),
            final_round: false,
            deadline_moves: 0,
        },
    )?;
    if pack.is_some() {
        PackRepo::lock(&transaction, event_id, now)?;
    }
    // D-125: the starter pack is posted in the announcement channel, so
    // anyone can download it, including a person who joins by sending a file.
    if let (Some(pack), Some(channel_id)) = (&pack, channel_id) {
        enqueue_pending(
            &transaction,
            event_id,
            &PendingDelivery::ChannelPack {
                channel_id: channel_id.to_string(),
                filename: pack.filename.clone(),
                sha256: pack.sha256.clone(),
                content: crate::engine::pack_channel_caption(
                    &pack.filename,
                    &settings.track_extensions(),
                ),
            },
            now,
        )?;
    }
    // Item 21: every early signup hears once that Round 1 started, with the
    // action and the deadline. With a pack, the pack is that message. A person
    // whose seed the host already added needs to do nothing.
    let format_line = match settings.track_extensions().as_slice() {
        [only] => format!("Use {}.", format_phrase(only)),
        _ => String::new(),
    };
    // D-126: a paused signup never reaches this path, but the caption uses
    // the judgement clock like every other deadline line.
    let clock = deadline_clock(&transaction, event_id, now)?;
    let shift = (now - clock).max(0);
    let pack_due = deadline_at + shift;
    let queue = settings.mode == crate::settings::Mode::Queue;
    for participant in ParticipantRepo::list_for_event(&transaction, event_id)? {
        let delivery = match (participant.membership, &pack) {
            (Membership::Seeded, _) => PendingDelivery::Dm {
                user_id: participant.user_id.clone(),
                content: crate::copy::round_one_started_seeded(queue).to_string(),
                file_ask: false,
            },
            (Membership::SignedUp, Some(pack)) => {
                let filename = crate::copy::pack_file_name(
                    &event.name,
                    queue,
                    &participant.display_name,
                    &pack.filename,
                );
                PendingDelivery::Pack {
                    user_id: participant.user_id.clone(),
                    sha256: pack.sha256.clone(),
                    caption: format!(
                        "{} {}",
                        crate::copy::round_one_started_pack(queue),
                        pack_caption(&filename, pack_due, clock, &settings.track_extensions(),)
                    ),
                    filename,
                }
            }
            (Membership::SignedUp, None) => PendingDelivery::Dm {
                user_id: participant.user_id.clone(),
                content: crate::copy::round_one_started(deadline_at, &format_line, queue),
                file_ask: true,
            },
            _ => continue,
        };
        enqueue_pending(&transaction, event_id, &delivery, now)?;
    }
    EventRepo::set_state(&transaction, event_id, EventState::Signup, now)?;
    EventRepo::set_seed_round_closed_at(&transaction, event_id, None)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        if settings.mode == Mode::Queue {
            "Seed intake opened"
        } else {
            "Seed round opened"
        },
        None,
        &serde_json::json!({
            "round": 1,
            "deadlineAt": deadline_at,
            "packId": pack.as_ref().map(|pack| pack.id.clone()),
        })
        .to_string(),
    )?;
    let mut effects = Vec::new();
    if let Some(channel_id) = channel_id.filter(|channel| !channel.trim().is_empty()) {
        let pack_line = pack
            .as_ref()
            .map(|pack| format!(" Pack: {}.", pack.filename))
            .unwrap_or_default();
        let make = if pack.is_some() {
            "The bot sends your starter pack in a DM. Make one track with it"
        } else {
            "Make one track"
        };
        let format_line = match settings.track_extensions().as_slice() {
            [only] => format!(" Use {}.", format_phrase(only)),
            _ => String::new(),
        };
        let about =
            crate::copy::about_line(settings.schedule_visibility.as_deref() == Some("Open"));
        // D-116: Round 1 is a normal round; the queue has no rounds.
        let opening = if settings.mode == Mode::Queue {
            "Joining is open."
        } else {
            "Round 1 is open."
        };
        effects.push(Effect::Channel {
            channel_id: channel_id.to_string(),
            content: format!(
                "{opening} {about} Run /swap join in this server. {make} and send it to the bot in a DM before <t:{deadline_at}:F>.{format_line}{pack_line}"
            ),
        });
        for effect in &effects {
            enqueue_effect(&transaction, event_id, effect, now)?;
        }
    }
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, channel_id, now);
    Ok(SeedOpenOutcome {
        deadline_at,
        pack_id: pack.map(|pack| pack.id),
        effects,
    })
}

/// The host action name for the first step (D-116, D-122): Round 1 in rounds
/// mode, joining in queue mode.
fn first_step_action(
    settings: &crate::settings::EventSettings,
    rounds: &'static str,
    queue: &'static str,
) -> &'static str {
    if settings.mode == crate::settings::Mode::Queue {
        queue
    } else {
        rounds
    }
}

/// Extend the seed deadline while Round 1 is open.
pub fn extend_seed_deadline(
    db: &Db,
    event_id: &str,
    deadline_at: i64,
    now: i64,
) -> Result<i64, EngineError> {
    let event = load_event(db, event_id)?;
    let action = first_step_action(
        &parse_settings(&event)?,
        "move the Round 1 deadline",
        "move the joining deadline",
    );
    require_state(&event, EventState::Signup, action, "signup")?;
    let deadline =
        crate::copy::first_deadline(parse_settings(&event)?.mode == crate::settings::Mode::Queue);
    if deadline_at <= now {
        return Err(EngineError::SeedRoundNotOpen);
    }
    let transaction = begin(db)?;
    let round = RoundRepo::get(&transaction, event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
    if round.status != RoundStatus::Open || round.kind != RoundKind::Seed {
        return Err(EngineError::SeedRoundClosed);
    }
    RoundRepo::set_deadline(&transaction, event_id, 1, deadline_at)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Seed deadline moved",
        None,
        &serde_json::json!({ "oldDeadlineAt": round.deadline_at, "newDeadlineAt": deadline_at })
            .to_string(),
    )?;
    // MSW-298: every seed DM froze the old deadline, and a pack that is
    // already in the outbox carries the old caption. The people who joined
    // hear the new one in their own DM, so no participant keeps a stale time.
    let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
    for participant in participants.iter().filter(|participant| {
        matches!(
            participant.membership,
            Membership::SignedUp | Membership::Seeded | Membership::Active
        ) && participant.role == Role::Participant
    }) {
        // R4 participant S2: only a Seeded person can replace the seed; a
        // host-added seed (Active) stays as it is.
        let (content, file_ask) = match participant.membership {
            Membership::Seeded => (
                format!(
                    "The {deadline} moved to <t:{deadline_at}:f>. Your seed is in; you can send a new file before then."
                ),
                true,
            ),
            Membership::Active => (
                format!("The {deadline} moved to <t:{deadline_at}:f>. Your seed is in."),
                false,
            ),
            _ => (
                format!(
                    "The {deadline} moved. Send one track file in this chat before <t:{deadline_at}:f>."
                ),
                true,
            ),
        };
        enqueue_effect(
            &transaction,
            event_id,
            &Effect::Dm {
                user_id: participant.user_id.clone(),
                content,
                file_ask,
            },
            now,
        )?;
    }
    commit(transaction)?;
    Ok(deadline_at)
}

/// What a reopened Round 1 changed that the host must confirm first (D-124).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReopenOutcome {
    /// The plan version that the reopen voided, when a draft plan existed.
    pub voided_plan: Option<u32>,
}

/// Reopen Round 1 before the schedule starts. A draft plan is void, and the
/// outcome reports it so the host app asks for the confirmation first
/// (D-124). Existing seeds stay. The host sets a new deadline.
pub fn reopen_seed_round(
    db: &Db,
    event_id: &str,
    deadline_at: i64,
    now: i64,
) -> Result<ReopenOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    let action = first_step_action(&settings, "reopen Round 1", "reopen joining");
    require_state(
        &event,
        EventState::ScheduleReview,
        action,
        "schedule review",
    )?;
    if deadline_at <= now {
        return Err(EngineError::SeedRoundNotOpen);
    }
    if !AssignmentRepo::list_active(db.conn(), event_id)?.is_empty() {
        return Err(EngineError::RoundNotResolved { round: 1 });
    }
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action,
            state: current.state,
            expected: "schedule review",
        });
    }
    let mut voided_plan = None;
    if let Some(plan) = PlanRepo::latest(&transaction, event_id)? {
        PlanRepo::void(&transaction, event_id, plan.version, now)?;
        voided_plan = Some(plan.version);
    }
    let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
    for mut participant in participants {
        if participant.membership != Membership::Active {
            continue;
        }
        participant.membership = if participant.role == Role::FillIn {
            Membership::SignedUp
        } else {
            Membership::Seeded
        };
        participant.updated_at = now;
        ParticipantRepo::upsert(&transaction, &participant)?;
    }
    let round = RoundRepo::get(&transaction, event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
    if round.status == RoundStatus::Closed {
        RoundRepo::set_status(&transaction, event_id, 1, RoundStatus::Open, now)?;
    }
    RoundRepo::set_deadline(&transaction, event_id, 1, deadline_at)?;
    EventRepo::set_state(&transaction, event_id, EventState::Signup, now)?;
    EventRepo::set_seed_round_closed_at(&transaction, event_id, None)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        if settings.mode == Mode::Queue {
            "Seed intake reopened"
        } else {
            "Seed round reopened"
        },
        None,
        &serde_json::json!({ "oldDeadlineAt": round.deadline_at, "newDeadlineAt": deadline_at })
            .to_string(),
    )?;
    commit(transaction)?;
    Ok(ReopenOutcome { voided_plan })
}

/// The host adds a person with a seed file on their behalf. This works in
/// Draft, in an open seed round, and before a queue starts. It does not
/// use the participant join path, so the audit names the host.
pub fn add_seeded_person_as(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &JoinRequest<'_>,
    now: i64,
) -> Result<JoinOutcome, EngineError> {
    if crate::blocks::is_blocked(db.conn(), request.event_id, request.user_id)? {
        return Err(EngineError::Blocked);
    }
    let event = load_event(db, request.event_id)?;
    let settings = parse_settings(&event)?;
    let paused_signup = paused_signup_in(db.conn(), request.event_id, event.state)?;
    let allowed = match event.state {
        EventState::Draft | EventState::Signup => true,
        EventState::ScheduleReview => settings.mode == crate::settings::Mode::Queue,
        EventState::Paused => paused_signup,
        _ => false,
    };
    if !allowed {
        return Err(EngineError::WrongEventState {
            action: "add a seeded person",
            state: event.state,
            expected: "draft, signup, schedule review for a queue event, or a paused signup",
        });
    }
    if event.state == EventState::Signup {
        let round =
            RoundRepo::get(db.conn(), request.event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
        if round.status != RoundStatus::Open {
            return Err(EngineError::SeedRoundClosed);
        }
    }
    let existing = ParticipantRepo::get(db.conn(), request.event_id, request.user_id)?;
    if let Some(existing) = &existing {
        match existing.membership {
            Membership::Left => return Err(EngineError::ParticipantLeft),
            Membership::Removed => return Err(EngineError::ParticipantRemoved),
            // A signed-up person may receive a host-added seed before joining
            // closes. A seeded or active person already has one.
            Membership::SignedUp => {}
            _ => return Err(EngineError::AlreadySeeded),
        }
    }
    let tracks = TrackRepo::list_for_event(db.conn(), request.event_id)?;
    if tracks.iter().any(|track| track.owner_id == request.user_id) {
        return Err(EngineError::AlreadySeeded);
    }
    require_track_format(&settings, request.filename)?;
    let validated = settings
        .file_policy()
        .validate(request.filename, request.bytes)?;
    let guard = NameGuard::for_sender(std::iter::once(request.display_name));
    let prepared = preparer.prepare(request.bytes, validated.kind, &validated.extension, &guard)?;
    let original_blob = store.store(request.bytes)?;
    let delivery_blob = if prepared.delivery == request.bytes {
        original_blob.clone()
    } else {
        store.store(&prepared.delivery)?
    };
    store_facts(db, request.event_id, &delivery_blob, &prepared, now)?;
    let pending: Vec<String> = LateSeedRepo::list_pending(db.conn(), request.event_id)?
        .into_iter()
        .map(|seed| seed.track_code)
        .collect();
    let secret_hex = EventRepo::secret_hex(db.conn(), request.event_id)?;
    let code = unique_track_code(&tracks, &pending, event.seed, secret_hex.as_deref());
    let mut file = file_record(
        request.event_id,
        &code,
        1,
        request.user_id,
        &validated,
        StoredVersion {
            delivery: &delivery_blob,
            original: &original_blob,
            prepared: &prepared,
        },
        now,
    );
    file.source = "host_added".to_string();
    let membership = if settings.mode == crate::settings::Mode::Queue {
        Membership::Active
    } else {
        Membership::Seeded
    };
    let queue_mode = settings.mode == crate::settings::Mode::Queue;
    let next = match event.state {
        EventState::Draft if queue_mode => {
            "Joining has not opened yet. The bot tells you here when it opens."
        }
        EventState::Draft => "Round 1 has not started yet. The bot tells you here when it starts.",
        EventState::ScheduleReview if queue_mode => {
            "Joining is closed. The host starts the queue soon."
        }
        EventState::ScheduleReview => "Round 1 is closed. The host is building the schedule.",
        _ => crate::copy::what_happens_next(queue_mode),
    };
    let can_change = crate::preferences::picks_tracks(&settings)
        && request.max_handoffs > crate::preferences::minimum_tracks(&settings);
    let cap = if crate::preferences::picks_tracks(&settings) {
        crate::delivery::change_limit_line(request.max_handoffs, can_change)
    } else {
        "The host sets how many tracks you claim. A claim is one track you take when it is offered."
            .to_string()
    };
    let receipt = format!(
        "The host added you to {}. {} {next}\n{cap}\n{}\n{}\n{}",
        event.name,
        crate::copy::seed_in(request.filename),
        "If your name is in the file, tell the host.",
        crate::copy::join_rules(settings.schedule_visibility.as_deref() == Some("Open")),
        crate::copy::second_account_rule()
    );
    let transaction = begin(db)?;
    ParticipantRepo::upsert(
        &transaction,
        &ParticipantRecord {
            event_id: request.event_id.to_string(),
            user_id: request.user_id.to_string(),
            display_name: request.display_name.to_string(),
            role: Role::Participant,
            membership,
            // A signed-up person keeps the timezone, readiness, cap, and join
            // time that they already chose. Only a new row takes the defaults.
            readiness: existing
                .as_ref()
                .map(|person| person.readiness)
                .unwrap_or(Readiness::Ready),
            timezone: existing
                .as_ref()
                .map(|person| person.timezone.clone())
                .unwrap_or_else(|| request.timezone.to_string()),
            max_handoffs: existing
                .as_ref()
                .map(|person| person.max_handoffs)
                .unwrap_or(request.max_handoffs),
            created_at: existing
                .as_ref()
                .map(|person| person.created_at)
                .unwrap_or(now),
            updated_at: now,
        },
    )?;
    TrackRepo::insert(
        &transaction,
        &TrackRecord {
            event_id: request.event_id.to_string(),
            code: code.clone(),
            owner_id: request.user_id.to_string(),
            state: TrackState::Seeded,
            created_at: now,
        },
    )?;
    FileRepo::insert(&transaction, &file)?;
    crate::inbound::remember_file_source(
        &transaction,
        request.event_id,
        &code,
        crate::inbound::host_file_source(&transaction, now)?,
    )?;
    AuditRepo::insert(
        &transaction,
        request.event_id,
        now,
        "Host",
        "Seed added for participant",
        Some(request.display_name),
        &serde_json::json!({
            "participantId": request.user_id,
            "trackCode": code,
            "sha256": delivery_blob.sha256,
            "onBehalf": true,
        })
        .to_string(),
    )?;
    enqueue_effect(
        &transaction,
        request.event_id,
        &Effect::Dm {
            user_id: request.user_id.to_string(),
            content: receipt,
            file_ask: false,
        },
        now,
    )?;
    if let Some(pack) = event_pack(&transaction, request.event_id)? {
        let deadline =
            RoundRepo::get(&transaction, request.event_id, 1)?.and_then(|round| round.deadline_at);
        let event = EventRepo::get(&transaction, request.event_id)?
            .ok_or_else(|| EngineError::EventNotFound(request.event_id.to_string()))?;
        let filename = crate::engine::delivered_pack_name(
            &transaction,
            &event,
            request.user_id,
            &pack.filename,
        )?;
        // D-126: a paused signup still takes a host-added person, and the
        // pack names the deadline at the pause clock.
        let clock = deadline_clock(&transaction, request.event_id, now)?;
        let shift = (now - clock).max(0);
        let caption = match deadline {
            // The caption names the shifted deadline. It judges it at the real
            // clock, so a deadline that already passed before the pause still
            // reads as passed (D-126).
            Some(at) => pack_caption(&filename, at + shift, now, &settings.track_extensions()),
            _ if settings.mode == crate::settings::Mode::Queue => {
                format!("Starter pack {filename}. The host opens joining later.")
            }
            _ => format!("Starter pack {filename}. The host opens Round 1 later."),
        };
        enqueue_pending(
            &transaction,
            request.event_id,
            &PendingDelivery::Pack {
                user_id: request.user_id.to_string(),
                filename,
                sha256: pack.sha256.clone(),
                caption,
            },
            now,
        )?;
    }
    commit(transaction)?;
    status_post::refresh_quietly(db, request.event_id, None, now);
    Ok(JoinOutcome {
        track_code: code,
        sha256: delivery_blob.sha256,
        original_sha256: original_blob.sha256,
        effects: Vec::new(),
        held: false,
        late_seed_id: None,
        replaced: false,
    })
}

pub fn join_with_seed(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &JoinRequest<'_>,
    now: i64,
) -> Result<JoinOutcome, EngineError> {
    join_with_seed_from(db, store, preparer, request, &[], now)
}

/// The seed intake with the names that the message gave for its author. The
/// scrub guards them with the display name of the request (D-108).
pub fn join_with_seed_from(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &JoinRequest<'_>,
    sender_names: &[&str],
    now: i64,
) -> Result<JoinOutcome, EngineError> {
    // D-110: a blocked person stores no seed. The check comes first, so the
    // file is never prepared or written.
    if crate::blocks::is_blocked(db.conn(), request.event_id, request.user_id)? {
        return Err(EngineError::Blocked);
    }
    let event = load_event(db, request.event_id)?;
    let settings = parse_settings(&event)?;
    // D-055: a pause freezes the clock, not the seed round. A seed still
    // arrives while the paused event was in signup.
    let paused_signup = paused_signup_in(db.conn(), request.event_id, event.state)?;
    // D-117: a late Round 1 track waits for the host in both modes, until the
    // host closes Round 1. After that no seed is taken.
    if event.state != EventState::Signup && !paused_signup {
        require_state(&event, EventState::Signup, "joining", "signup")?;
    }
    require_track_format(&settings, request.filename)?;
    let validated = settings
        .file_policy()
        .validate(request.filename, request.bytes)?;
    let seed_deadline;
    let seed_clock;
    let late = {
        let round =
            RoundRepo::get(db.conn(), request.event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
        if round.status != RoundStatus::Open {
            return Err(EngineError::SeedRoundClosed);
        }
        seed_deadline = round.deadline_at;
        // D-126: a pause freezes the seed deadline too.
        seed_clock = deadline_clock(db.conn(), request.event_id, now)?;
        seed_clock > round.deadline_at.ok_or(EngineError::SeedRoundNotOpen)?
    };
    let secret_hex = EventRepo::secret_hex(db.conn(), request.event_id)?;

    let existing = ParticipantRepo::get(db.conn(), request.event_id, request.user_id)?;
    if let Some(existing) = &existing {
        match existing.membership {
            Membership::Left => return Err(EngineError::ParticipantLeft),
            Membership::Removed => return Err(EngineError::ParticipantRemoved),
            _ => {}
        }
    }

    let tracks = TrackRepo::list_for_event(db.conn(), request.event_id)?;
    let owned = tracks
        .iter()
        .find(|track| track.owner_id == request.user_id)
        .cloned();
    if owned.is_some() && late {
        return Err(EngineError::SeedDeadlinePassed);
    }

    let guard = NameGuard::for_sender(
        std::iter::once(request.display_name).chain(sender_names.iter().copied()),
    );
    let prepared = preparer.prepare(request.bytes, validated.kind, &validated.extension, &guard)?;
    let original_blob = store.store(request.bytes)?;
    let delivery_blob = if prepared.delivery == request.bytes {
        original_blob.clone()
    } else {
        store.store(&prepared.delivery)?
    };
    store_facts(db, request.event_id, &delivery_blob, &prepared, now)?;

    if let Some(track) = owned {
        let file = file_record(
            request.event_id,
            &track.code,
            1,
            request.user_id,
            &validated,
            StoredVersion {
                delivery: &delivery_blob,
                original: &original_blob,
                prepared: &prepared,
            },
            now,
        );
        let receipt = Effect::Dm {
            user_id: request.user_id.to_string(),
            content: format!(
                "{} It replaces your earlier file. The newest file before the deadline counts.",
                crate::copy::seed_in(request.filename)
            ),
            file_ask: false,
        };
        let transaction = begin(db)?;
        let current = EventRepo::get(&transaction, request.event_id)?
            .ok_or_else(|| EngineError::EventNotFound(request.event_id.to_string()))?;
        if current.state != EventState::Signup
            && !paused_signup_in(&transaction, request.event_id, current.state)?
        {
            return Err(EngineError::WrongEventState {
                action: "seed replacement",
                state: current.state,
                expected: "signup",
            });
        }
        let current_round = RoundRepo::get(&transaction, request.event_id, 1)?
            .ok_or(EngineError::SeedRoundNotOpen)?;
        if current_round.status != RoundStatus::Open {
            return Err(EngineError::SeedRoundClosed);
        }
        let clock = deadline_clock(&transaction, request.event_id, now)?;
        if current_round
            .deadline_at
            .is_some_and(|deadline| clock > deadline)
        {
            return Err(EngineError::SeedDeadlinePassed);
        }
        if !FileRepo::replace_v1(&transaction, request.event_id, &track.code, &file)? {
            return Err(EngineError::NoFile(track.code.clone()));
        }
        AuditRepo::insert(
            &transaction,
            request.event_id,
            now,
            "Participant",
            "Seed replaced",
            Some(&track.code),
            &serde_json::json!({ "userId": request.user_id, "sha256": original_blob.sha256 })
                .to_string(),
        )?;
        // R3 S3: one receipt per stored file, even when the text repeats.
        crate::delivery::enqueue_pending_once(
            &transaction,
            request.event_id,
            &crate::delivery::PendingDelivery::from_effect(&receipt),
            &format!("seed:{}:{}:{now}", track.code, &original_blob.sha256[..16]),
            now,
        )?;
        commit(transaction)?;
        status_post::refresh_quietly(db, request.event_id, None, now);
        return Ok(JoinOutcome {
            track_code: track.code,
            sha256: delivery_blob.sha256,
            original_sha256: original_blob.sha256,
            effects: vec![receipt],
            held: false,
            late_seed_id: None,
            replaced: true,
        });
    }

    let pending: Vec<String> = LateSeedRepo::list_pending(db.conn(), request.event_id)?
        .into_iter()
        .map(|seed| seed.track_code)
        .collect();
    let code = unique_track_code(&tracks, &pending, event.seed, secret_hex.as_deref());
    let file = file_record(
        request.event_id,
        &code,
        1,
        request.user_id,
        &validated,
        StoredVersion {
            delivery: &delivery_blob,
            original: &original_blob,
            prepared: &prepared,
        },
        now,
    );

    if late {
        let late_id = format!(
            "l{}",
            &swap_files::sha256_hex(format!("msw-late-seed:{now}:{}", request.user_id).as_bytes())
                [..16]
        );
        let arrived = "after the deadline";
        // R3 S3: a second late file replaces the first pending one, and the
        // receipt says so.
        let replaces = if LateSeedRepo::list_pending(db.conn(), request.event_id)?
            .iter()
            .any(|seed| seed.user_id == request.user_id)
        {
            " It replaces the file you sent before."
        } else {
            ""
        };
        let receipt = Effect::Dm {
            user_id: request.user_id.to_string(),
            content: format!(
                "Your seed arrived {arrived}: `{}`.{replaces} The host must approve it. You get a message here when the host decides.",
                request.filename.replace('`', "")
            ),
            file_ask: false,
        };
        let transaction = begin(db)?;
        let current = EventRepo::get(&transaction, request.event_id)?
            .ok_or_else(|| EngineError::EventNotFound(request.event_id.to_string()))?;
        // D-126: a paused signup keeps taking seeds, so a late seed there is
        // held for the host like a late seed in an open signup.
        if current.state != EventState::Signup
            && !paused_signup_in(&transaction, request.event_id, current.state)?
        {
            return Err(EngineError::WrongEventState {
                action: "late seed",
                state: current.state,
                expected: "signup",
            });
        }
        let current_round = RoundRepo::get(&transaction, request.event_id, 1)?
            .ok_or(EngineError::SeedRoundNotOpen)?;
        if current_round.status != RoundStatus::Open {
            return Err(EngineError::SeedRoundClosed);
        }
        LateSeedRepo::insert(
            &transaction,
            &LateSeedRecord {
                id: late_id.clone(),
                event_id: request.event_id.to_string(),
                user_id: request.user_id.to_string(),
                display_name: request.display_name.to_string(),
                timezone: request.timezone.to_string(),
                max_handoffs: request.max_handoffs,
                track_code: code.clone(),
                filename: request.filename.to_string(),
                sha256: delivery_blob.sha256.clone(),
                original_sha256: original_blob.sha256.clone(),
                size: delivery_blob.size,
                extension: validated.extension.clone(),
                storage_path: delivery_blob.relative_path.clone(),
                original_storage_path: Some(original_blob.relative_path.clone()),
                audio_verified: prepared.audio_verified,
                scrub_summary_json: prepared.scrub_summary_json.clone(),
                status: "pending".to_string(),
                created_at: now,
                decided_at: None,
            },
        )?;
        AuditRepo::insert(
            &transaction,
            request.event_id,
            now,
            "Participant",
            "Late seed held",
            Some(&code),
            &serde_json::json!({ "userId": request.user_id, "lateSeedId": late_id }).to_string(),
        )?;
        crate::cohost_card::open_cards(
            &transaction,
            request.event_id,
            &late_id,
            &crate::cohost_card::CardDecision::LateSeed {
                late_seed_id: late_id.clone(),
                track_code: code.clone(),
            },
            now,
        )?;
        crate::delivery::enqueue_pending_once(
            &transaction,
            request.event_id,
            &crate::delivery::PendingDelivery::from_effect(&receipt),
            &format!("late_seed:{late_id}"),
            now,
        )?;
        commit(transaction)?;
        status_post::refresh_quietly(db, request.event_id, None, now);
        return Ok(JoinOutcome {
            track_code: code,
            sha256: delivery_blob.sha256,
            original_sha256: original_blob.sha256,
            effects: vec![receipt],
            held: true,
            late_seed_id: Some(late_id),
            replaced: false,
        });
    }

    let participant = ParticipantRecord {
        event_id: request.event_id.to_string(),
        user_id: request.user_id.to_string(),
        display_name: request.display_name.to_string(),
        role: Role::Participant,
        membership: Membership::Seeded,
        readiness: Readiness::Ready,
        timezone: request.timezone.to_string(),
        max_handoffs: request.max_handoffs,
        created_at: now,
        updated_at: now,
    };
    let track = TrackRecord {
        event_id: request.event_id.to_string(),
        code: code.clone(),
        owner_id: request.user_id.to_string(),
        state: TrackState::Seeded,
        created_at: now,
    };
    // A person who joins by sending a file never read the join DM. The
    // receipt carries the rules, the name rule, the cap, and the deadline
    // (MSW-299): the seed-by-file path is a real way in, not a shortcut.
    let can_change = crate::preferences::picks_tracks(&settings)
        && request.max_handoffs > crate::preferences::minimum_tracks(&settings);
    let cap = if !crate::preferences::picks_tracks(&settings) {
        "The host sets how many tracks you claim. A claim is one track you take when it is offered."
            .to_string()
    } else {
        crate::delivery::change_limit_line(request.max_handoffs, can_change)
    };
    // D-126: a receipt sent during a pause names the deadline as the person
    // will see it after the resume, not the raw stored time.
    let shift = (now - seed_clock).max(0);
    let replace_due = seed_deadline
        .map(|at| format!(" before <t:{}:f>", at + shift))
        .unwrap_or_else(|| " before the deadline".to_string());
    let open_schedule = settings.schedule_visibility.as_deref() == Some("Open");
    let receipt = Effect::Dm {
        user_id: request.user_id.to_string(),
        content: format!(
            "{} If your name is in the file, send a fixed file{replace_due}. A new file replaces the old one.\n{}\n{cap}\n{}\n{}",
            crate::copy::seed_in(request.filename),
            crate::copy::what_happens_next(settings.mode == crate::settings::Mode::Queue),
            crate::copy::join_rules(open_schedule),
            crate::copy::second_account_rule()
        ),
        file_ask: true,
    };
    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, request.event_id)?
        .ok_or_else(|| EngineError::EventNotFound(request.event_id.to_string()))?;
    if current.state != EventState::Signup
        && !paused_signup_in(&transaction, request.event_id, current.state)?
    {
        return Err(EngineError::WrongEventState {
            action: "seed intake",
            state: current.state,
            expected: "signup",
        });
    }
    let current_round =
        RoundRepo::get(&transaction, request.event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
    let clock = deadline_clock(&transaction, request.event_id, now)?;
    if current_round.status != RoundStatus::Open
        || current_round
            .deadline_at
            .is_some_and(|deadline| clock > deadline)
    {
        return Err(EngineError::SeedRoundClosed);
    }
    ParticipantRepo::upsert(&transaction, &participant)?;
    TrackRepo::insert(&transaction, &track)?;
    FileRepo::insert(&transaction, &file)?;
    crate::inbound::remember_file_source(
        &transaction,
        request.event_id,
        &code,
        crate::inbound::host_file_source(&transaction, now)?,
    )?;
    enqueue_effect(&transaction, request.event_id, &receipt, now)?;
    commit(transaction)?;
    status_post::refresh_quietly(db, request.event_id, None, now);

    Ok(JoinOutcome {
        track_code: code,
        sha256: delivery_blob.sha256,
        original_sha256: original_blob.sha256,
        effects: vec![receipt],
        held: false,
        late_seed_id: None,
        replaced: false,
    })
}

pub fn pending_late_seeds(db: &Db, event_id: &str) -> Result<Vec<LateSeedRecord>, EngineError> {
    Ok(LateSeedRepo::list_pending(db.conn(), event_id)?)
}

/// The host review of one held seed (MSW-091). `reason_code` is
/// `signup_closed` when Round 1 is closed. The quota fields stay for the host
/// DTO and are empty since D-117.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LateSeedFeasibility {
    pub allowed: bool,
    pub reason_code: Option<&'static str>,
    pub reason: Option<&'static str>,
    /// The event claim cap, when the event has one. The screen shows it with
    /// the quota so the host can read "cap plus one allowance".
    pub claim_cap: Option<u32>,
    /// The claims of the late joiner in a capped queue event: the claim cap
    /// plus one.
    pub late_joiner_quota: Option<u32>,
    /// The minimum number of other people who edit the late track in a
    /// capped queue event.
    pub track_min_editors: Option<u32>,
}

pub fn late_seed_feasibility(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    now: i64,
) -> Result<LateSeedFeasibility, EngineError> {
    late_seed_feasibility_on(db.conn(), event_id, late_seed_id, now)
}

fn late_seed_feasibility_on(
    conn: &Connection,
    event_id: &str,
    late_seed_id: &str,
    _now: i64,
) -> Result<LateSeedFeasibility, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = parse_settings(&event)?;
    let seed = LateSeedRepo::get(conn, event_id, late_seed_id)?
        .ok_or_else(|| EngineError::LateSeedNotFound(late_seed_id.to_string()))?;
    if seed.status != "pending" {
        return Err(EngineError::LateSeedNotPending);
    }
    let refuse = |code: &'static str, reason: &'static str| LateSeedFeasibility {
        allowed: false,
        reason_code: Some(code),
        reason: Some(reason),
        claim_cap: settings.queue_claims_per_participant,
        late_joiner_quota: None,
        track_min_editors: None,
    };
    // D-117: in both modes a late Round 1 track waits for the host until the
    // host closes Round 1. After that no late seed is taken. D-126: a paused
    // signup keeps taking seeds, so its held seeds stay reviewable.
    let open = event.state == EventState::Signup || paused_signup_in(conn, event_id, event.state)?;
    Ok(if open {
        LateSeedFeasibility {
            allowed: true,
            reason_code: None,
            reason: None,
            claim_cap: settings.queue_claims_per_participant,
            late_joiner_quota: None,
            track_min_editors: None,
        }
    } else {
        refuse(
            "signup_closed",
            crate::copy::first_step_closed(settings.mode == crate::settings::Mode::Queue),
        )
    })
}

/// Accept a held seed while Round 1 is open. It becomes a normal v1 seed in
/// both modes (D-117).
pub fn accept_late_seed(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    now: i64,
) -> Result<LateSeedRecord, EngineError> {
    accept_late_seed_as(db, event_id, late_seed_id, now, &crate::cohost::Actor::Host)
}

pub fn accept_late_seed_as(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<LateSeedRecord, EngineError> {
    let transaction = begin(db)?;
    require_actor(&transaction, event_id, actor, now)?;
    // Read the event in the write transaction: a reveal or a pause can land
    // while the host dialog is open.
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = parse_settings(&event)?;
    // D-126: a paused signup keeps taking seeds, so a seed held in that
    // signup stays reviewable.
    if event.state != EventState::Signup && !paused_signup_in(&transaction, event_id, event.state)?
    {
        return Err(EngineError::WrongEventState {
            action: "late seed accept",
            state: event.state,
            expected: "signup",
        });
    }
    let round = RoundRepo::get(&transaction, event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
    if round.status != RoundStatus::Open {
        return Err(EngineError::SeedRoundClosed);
    }
    let feasibility = late_seed_feasibility_on(&transaction, event_id, late_seed_id, now)?;
    if !feasibility.allowed {
        return Err(EngineError::LateSeedInfeasible(
            feasibility.reason.unwrap_or_default().to_string(),
        ));
    }
    let seed = LateSeedRepo::get(&transaction, event_id, late_seed_id)?
        .ok_or_else(|| EngineError::LateSeedNotFound(late_seed_id.to_string()))?;
    let tracks = TrackRepo::list_for_event(&transaction, event_id)?;
    if tracks.iter().any(|track| track.owner_id == seed.user_id)
        || tracks.iter().any(|track| track.code == seed.track_code)
    {
        return Err(EngineError::AlreadySeeded);
    }
    ParticipantRepo::upsert(
        &transaction,
        &ParticipantRecord {
            event_id: event_id.to_string(),
            user_id: seed.user_id.clone(),
            display_name: seed.display_name.clone(),
            role: Role::Participant,
            membership: Membership::Seeded,
            readiness: Readiness::Ready,
            timezone: seed.timezone.clone(),
            max_handoffs: feasibility.late_joiner_quota.unwrap_or(seed.max_handoffs),
            created_at: now,
            updated_at: now,
        },
    )?;
    TrackRepo::insert(
        &transaction,
        &TrackRecord {
            event_id: event_id.to_string(),
            code: seed.track_code.clone(),
            owner_id: seed.user_id.clone(),
            state: TrackState::Seeded,
            created_at: now,
        },
    )?;
    FileRepo::insert(
        &transaction,
        &FileRecord {
            id: format!("{event_id}:{}:1", seed.track_code),
            event_id: event_id.to_string(),
            track_code: seed.track_code.clone(),
            version: 1,
            holder_id: seed.user_id.clone(),
            sha256: seed.sha256.clone(),
            size: seed.size,
            extension: seed.extension.clone(),
            storage_path: seed.storage_path.clone(),
            original_sha256: Some(seed.original_sha256.clone()),
            original_storage_path: seed.original_storage_path.clone(),
            audio_verified: seed.audio_verified,
            scrub_summary_json: seed.scrub_summary_json.clone(),
            created_at: now,
            source: "participant".to_string(),
            basis_version: None,
            extra_material: false,
        },
    )?;
    crate::inbound::remember_file_source(
        &transaction,
        event_id,
        &seed.track_code,
        crate::inbound::host_file_source(&transaction, now)?,
    )?;
    LateSeedRepo::set_status(&transaction, event_id, late_seed_id, "accepted", now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &actor.label(),
        "Late seed accepted",
        Some(&seed.track_code),
        &with_actor(
            serde_json::json!({ "lateSeedId": late_seed_id, "userId": seed.user_id }),
            actor,
        ),
    )?;
    // D-113: the receipt names the seed, never the track code.
    let lead = if actor.is_cohost() {
        "Your late seed is in."
    } else {
        "The host accepted your late seed."
    };
    let max = seed.max_handoffs;
    let can_change = crate::preferences::picks_tracks(&settings)
        && max > crate::preferences::minimum_tracks(&settings);
    let cap = if !crate::preferences::picks_tracks(&settings) {
        "The host sets how many tracks you claim. A claim is one track you take when it is offered."
            .to_string()
    } else {
        crate::delivery::change_limit_line(max, can_change)
    };
    let rules = crate::copy::join_rules(settings.schedule_visibility.as_deref() == Some("Open"));
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::Dm {
            user_id: seed.user_id.clone(),
            content: format!(
                "{} You're in. {}\n{cap}\n{}\n{rules}\n{}",
                lead,
                crate::copy::what_happens_next(settings.mode == Mode::Queue),
                crate::copy::NAME_RULE,
                crate::copy::second_account_rule(),
            ),
            file_ask: false,
        },
        now,
    )?;
    commit(transaction)?;
    Ok(seed)
}

pub fn reject_late_seed(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    reason: &str,
    now: i64,
) -> Result<(), EngineError> {
    reject_late_seed_as(
        db,
        event_id,
        late_seed_id,
        reason,
        now,
        &crate::cohost::Actor::Host,
    )
}

pub fn reject_late_seed_as(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    reason: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    // D-126: a paused signup keeps taking seeds, so its held seed can still
    // be rejected.
    if event.state != EventState::Signup && !paused_signup_in(&transaction, event_id, event.state)?
    {
        return Err(EngineError::WrongEventState {
            action: "late seed reject",
            state: event.state,
            expected: "signup",
        });
    }
    require_actor(&transaction, event_id, actor, now)?;
    let seed = LateSeedRepo::get(&transaction, event_id, late_seed_id)?
        .ok_or_else(|| EngineError::LateSeedNotFound(late_seed_id.to_string()))?;
    if seed.status != "pending" {
        return Err(EngineError::LateSeedNotPending);
    }
    let queue = parse_settings(&event)?.mode == Mode::Queue;
    LateSeedRepo::set_status(&transaction, event_id, late_seed_id, "rejected", now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &actor.label(),
        "Late seed rejected",
        Some(&seed.track_code),
        &with_actor(
            serde_json::json!({ "lateSeedId": late_seed_id, "reason": reason }),
            actor,
        ),
    )?;
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::Dm {
            user_id: seed.user_id.clone(),
            content: crate::copy::seed_not_added(queue).to_string(),
            file_ask: false,
        },
        now,
    )?;
    commit(transaction)?;
    Ok(())
}
