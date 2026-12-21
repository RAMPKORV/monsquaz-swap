//! Mission control: the event summary, the next action, round rows, and bot health.

use swap_core::{AssignmentStatus, EventState, Membership, Role, RoundStatus};
use swap_db::{
    AssignmentRepo, AuditRepo, Db, DeadlineRepo, EventRecord, EventRepo, LateSeedRepo, PackRepo,
    ParticipantRepo, PlanRepo, RoundRepo, TrackRepo,
};
use swap_engine::{
    EventSettings, Mode, QueuePhase, fill_in_candidates, next_queue_release, paused_since,
    pending_late_seeds, queue_coverage, queue_done, queue_phase, queue_release_wall_times,
    queue_title_deadline, queue_title_window_passed, queue_tracks_out, unresolved_turns,
    unresolved_turns_for_rounds,
};
use tauri::{AppHandle, Manager, State};

use super::{
    ActivityDto, BotHealthDto, DecisionDto, EventFactDto, EventSummaryDto, GapReasonDto, HoleDto,
    JoinInfoDto, MissionControlDto, NextActionDto, PassedTurnDto, QueueGapDto, QueueOverviewDto,
    RoundRowDto, SeedReviewDto, SettingsDto, TimelineStepDto, assignment_state_label,
    audit_entries, capital, current_event, current_exchange_index, first_tracks_line,
    format_local_time, late_seed_dto, now_secs, open_db_read, outage_length, read_settings,
    track_label, track_owners, turn_is_stranded, unresolved_dtos,
};

pub(super) fn summary(db: &Db, event: &EventRecord) -> Result<EventSummaryDto, String> {
    let participants =
        ParticipantRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let plan = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let current_exchange = current_exchange_index(db, &event.id)?;
    let seed_round = RoundRepo::get(db.conn(), &event.id, 1).map_err(|error| error.to_string())?;
    let seed_round_open = seed_round
        .as_ref()
        .is_some_and(|round| round.status == RoundStatus::Open);
    // A closed round has no deadline on the card. The reveal closes a round
    // (D-128), and the seed round also closes when the host moves on.
    let seed_deadline_at = if seed_round_open {
        seed_round.as_ref().and_then(|round| round.deadline_at)
    } else {
        None
    };
    let late_seed_count = LateSeedRepo::list_pending(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .len();
    let pack_id = PackRepo::get_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .map(|pack| pack.id);
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let active = swap_engine::counts::people(&participants);
    let fill_ins = swap_engine::counts::fill_ins(&participants);
    // MSW-285: one round rule. The plan fixes it; before a plan the seed
    // count and the host cap decide.
    let exchange_rounds = swap_engine::counts::exchange_rounds(
        plan.as_ref().map(|plan| plan.rounds),
        tracks.len(),
        settings.rounds,
    );
    let total_rounds = swap_engine::counts::total_rounds(
        plan.as_ref().map(|plan| plan.rounds),
        seed_round.is_some(),
        tracks.len(),
        settings.rounds,
    );
    let claim_cap = match settings.mode {
        Mode::Queue => {
            swap_engine::counts::claim_cap(settings.queue_claims_per_participant, tracks.len())
        }
        // A classic person edits one track per editing round.
        Mode::Classic if exchange_rounds > 0 => exchange_rounds.min(20) as usize,
        Mode::Classic => 20,
    };
    let round = if seed_round_open {
        1
    } else if current_exchange > 0 {
        current_exchange + 1
    } else if seed_round.is_some() {
        // The seed round is Round 1, complete, before Round 2 opens. Never
        // "Round 0 complete" (MSW-253).
        1
    } else {
        0
    };
    // The current round is complete apart from stranded turns when the only
    // unresolved turns are tracks that no person can take (MSW-253). Then
    // nothing is open and the next step is the next round.
    let stranded_only = if current_exchange > 0 && settings.mode == Mode::Classic {
        let turns = unresolved_turns(db, &event.id, current_exchange - 1)
            .map_err(|error| error.to_string())?;
        !turns.is_empty()
            && turns
                .iter()
                .all(|turn| turn_is_stranded(db, &event.id, turn))
    } else {
        false
    };
    let round_deadline_at = if seed_round_open {
        seed_deadline_at
    } else if round >= 2 {
        // The round ends when its last open turn ends. An extension or a
        // fill-in can carry a turn past the nominal round row, and the host
        // must read the same close in the header, the calm line, and facts.
        let nominal = RoundRepo::get(db.conn(), &event.id, round)
            .map_err(|error| error.to_string())?
            .and_then(|record| record.deadline_at);
        let latest_turn = assignments
            .iter()
            .filter(|assignment| assignment.round + 2 == round)
            .filter(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Offered
                        | AssignmentStatus::Claimed
                        | AssignmentStatus::Overdue
                )
            })
            .filter_map(|assignment| assignment.due_at)
            .max();
        nominal.max(latest_turn)
    } else {
        None
    };
    let round_open = assignments.iter().any(|assignment| {
        matches!(
            assignment.status,
            AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
        )
    }) || (!seed_round_open
        && current_exchange > 0
        && !stranded_only
        && !unresolved_turns(db, &event.id, current_exchange - 1)
            .map(|turns| turns.is_empty())
            .unwrap_or(true));
    // D-124: a queue has no rounds. A long queue can open more waves than the
    // track count suggests, so the tracks-derived exchange count must never
    // mark Reveal current while the queue still has a turn to offer.
    // D-126: the engine says a stopped queue is done only when no turn is
    // open, so the page never calls a blocked reveal ready.
    let queue_done = if settings.mode == Mode::Queue && event.state == EventState::Active {
        Some(queue_done(db, &event.id, now_secs()).map_err(|error| error.to_string())?)
    } else {
        None
    };
    let (phase, next_round) = match queue_done {
        Some(true) => ("rounds-complete", None),
        Some(false) => ("exchange-round", None),
        None => event_phase(
            event.state,
            seed_round_open,
            seed_round.is_some(),
            current_exchange,
            exchange_rounds,
            round_open,
        ),
    };
    Ok(EventSummaryDto {
        id: event.id.clone(),
        name: event.name.clone(),
        mode: match settings.mode {
            Mode::Classic => "Classic".to_string(),
            Mode::Queue => "Queue".to_string(),
        },
        host_timezone: settings
            .host_timezone
            .clone()
            .unwrap_or_else(|| "UTC".to_string()),
        stage: match event.state {
            EventState::Draft => "Setup",
            EventState::Signup => "Join phase",
            EventState::ScheduleReview => "Schedule review",
            EventState::Active => "Active",
            EventState::Paused => "Paused",
            EventState::Reveal | EventState::Archived => "Reveal",
        }
        .to_string(),
        participants: active,
        // A leaver's track is still in the album, but it is not a seed that
        // can be locked. "Every seed is in" must look at present seeders.
        seeded: swap_engine::counts::active_seeders(&participants),
        fill_ins,
        tracks: tracks.len(),
        round,
        exchange_rounds,
        total_rounds,
        rounds: total_rounds,
        exchange_cap: settings.rounds,
        claim_cap,
        seed_round_open,
        seed_deadline_at,
        late_seed_count,
        has_pack: pack_id.is_some(),
        pack_id,
        rotation: match settings.rotation() {
            swap_core::GroupRotation::Participants => "Participants",
            swap_core::GroupRotation::TrackPools => "Track pools",
            swap_core::GroupRotation::MergeResplit => "Merge/re-split",
        },
        open_schedule: settings.schedule_visibility.as_deref() == Some("Open"),
        handoff_policy: settings
            .handoff_policy
            .clone()
            .unwrap_or_else(|| "Strict".to_string()),
        fill_in_flow: match settings.fill_in_flow {
            swap_engine::FillInFlow::HostAppoints => "host_appoints",
            swap_engine::FillInFlow::AutoChain => "auto_chain",
            swap_engine::FillInFlow::HostList => "host_list",
        }
        .to_string(),
        fill_in_window_hours: settings.fill_in_window_secs / 3600,
        fill_in_claim_window_hours: settings.fill_in_claim_window_secs / 3600,
        round_window_hours: settings.round_window_secs / 3600,
        reveal_estimate_at: reveal_estimate(
            phase,
            now_secs(),
            round,
            exchange_rounds,
            round_deadline_at,
            seed_deadline_at,
            settings.round_window_secs,
            settings.final_round_secs(),
        ),
        round_deadline_at,
        phase: phase.to_string(),
        next_round,
        paused_at: if event.state == EventState::Paused {
            paused_since(db, &event.id).map_err(|error| error.to_string())?
        } else {
            None
        },
        paused_secs: if event.state == EventState::Paused {
            paused_since(db, &event.id)
                .map_err(|error| error.to_string())?
                .map(|paused_at| swap_engine::counts::pause_secs(now_secs(), paused_at))
        } else {
            None
        },
    })
}

/// The next action after the last round: the reveal, or the channel map
/// when no reveal channel is mapped yet.
/// D-122: the host's close step. Rounds mode ends Round 1 (and joining with
/// it); the queue has no rounds, so it closes joining.
pub(super) fn close_label(mode: Mode) -> &'static str {
    if mode == Mode::Queue {
        "Close joining"
    } else {
        "Close Round 1"
    }
}

/// The close step inside a sentence: "close joining" or "close Round 1".
pub(super) fn close_verb(mode: Mode) -> &'static str {
    if mode == Mode::Queue {
        "close joining"
    } else {
        "close Round 1"
    }
}

fn reveal_next_action(reveal_channel_mapped: bool) -> NextActionDto {
    if reveal_channel_mapped {
        NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Reveal the event".to_string(),
            detail: "Every planned round is complete. Reveal publishes the credits to the reveal channel.".to_string(),
            action_label: "Reveal event".to_string(),
            secondary_label: None,
            tone: "attention".to_string(),
        }
    } else {
        NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Map the reveal channel".to_string(),
            detail: "Every planned round is complete. Map the reveal channel before you reveal the event.".to_string(),
            action_label: "Map the reveal channel".to_string(),
            secondary_label: None,
            tone: "attention".to_string(),
        }
    }
}

/// Name the phase explicitly instead of overloading round 0. `opened` is the
/// number of exchange rounds opened so far.
fn event_phase(
    state: EventState,
    seed_round_open: bool,
    seed_round_exists: bool,
    opened: u32,
    exchange_rounds: u32,
    round_open: bool,
) -> (&'static str, Option<u32>) {
    match state {
        EventState::Draft if !seed_round_exists => ("setup", None),
        EventState::Reveal | EventState::Archived => ("revealed", None),
        EventState::Paused => ("paused", None),
        _ if seed_round_open => ("seed-round", None),
        EventState::Active if round_open => ("exchange-round", None),
        EventState::Active if opened < exchange_rounds => ("between-rounds", Some(opened + 2)),
        EventState::Active => ("rounds-complete", None),
        _ if opened == 0 => ("seed-complete", Some(2)),
        _ => ("between-rounds", Some(opened + 2)),
    }
}

/// The first possible reveal instant, from the current phase (D-067). Future
/// exchange rounds use the event windows; the final exchange round uses the
/// final window. The caller labels the result as an estimate.
#[allow(clippy::too_many_arguments)]
fn reveal_estimate(
    phase: &str,
    now: i64,
    round: u32,
    exchange_rounds: u32,
    round_deadline_at: Option<i64>,
    seed_deadline_at: Option<i64>,
    round_window_secs: i64,
    final_round_window_secs: i64,
) -> Option<i64> {
    if exchange_rounds == 0 {
        return None;
    }
    let normal = round_window_secs.max(1);
    let final_window = final_round_window_secs.max(1);
    let after = |remaining: u32| {
        if remaining == 0 {
            0
        } else {
            normal * i64::from(remaining - 1) + final_window
        }
    };
    match phase {
        "seed-round" => seed_deadline_at.map(|deadline| deadline + after(exchange_rounds)),
        "seed-complete" => Some(now + after(exchange_rounds)),
        "exchange-round" => {
            let remaining_after = exchange_rounds.saturating_sub(round.saturating_sub(1));
            Some(round_deadline_at.unwrap_or(now) + after(remaining_after))
        }
        "between-rounds" => {
            let remaining_after = exchange_rounds.saturating_sub(round.saturating_sub(1));
            Some(now + after(remaining_after))
        }
        "rounds-complete" => Some(now),
        _ => None,
    }
}

#[tauri::command]
pub async fn host_mission_control(
    app: AppHandle,
    runtime: State<'_, crate::setup_host::BotRuntime>,
) -> Result<MissionControlDto, String> {
    let db = open_db_read(&app)?;
    let mut settings = read_settings(&app).unwrap_or_default();
    if let Ok(status) = crate::setup_host::status(&runtime, &settings.token_storage).await
        && !status.keychain_error
    {
        settings.bot_configured = status.configured;
        settings.token_storage = status.token_storage;
    }
    let gateway = {
        #[cfg(feature = "live")]
        {
            app.state::<crate::live_runtime::LiveRuntime>().health()
        }
        #[cfg(not(feature = "live"))]
        {
            None
        }
    };
    // The lock row is part of the mission payload, so the shell pill is right
    // before the Backups card has ever mounted (MSW-207).
    let writer = crate::backup_host::writer_snapshot(&app, db.conn());
    let audio = app.state::<crate::audio::AudioSupport>().status();
    mission_control_with_health(&db, &settings, gateway, writer, audio)
}

#[cfg(test)]
pub(super) fn mission_control(
    db: &Db,
    settings: &SettingsDto,
) -> Result<MissionControlDto, String> {
    mission_control_with_health(
        db,
        settings,
        None,
        None,
        crate::audio::AudioStatusDto::missing_for_test(),
    )
}

pub(super) fn mission_control_with_health(
    db: &Db,
    settings: &SettingsDto,
    gateway: Option<swap_discord::GatewayHealth>,
    writer: Option<crate::backup_host::WriterDto>,
    audio: crate::audio::AudioStatusDto,
) -> Result<MissionControlDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(MissionControlDto {
            first_run: true,
            event: None,
            bot: bot_health(settings, false, gateway.as_ref()),
            writer,
            next_action: None,
            decisions: Vec::new(),
            activity: Vec::new(),
            timeline: Vec::new(),
            facts: Vec::new(),
            audio,
            join: JoinInfoDto {
                formats: swap_files::DEFAULT_EXTENSIONS
                    .iter()
                    .map(|extension| (*extension).to_string())
                    .collect(),
                max_file_mib: swap_files::DEFAULT_MAX_SIZE / (1024 * 1024),
            },
            late_seeds: Vec::new(),
            queue_overview: None,
            open_round: false,
            rounds: Vec::new(),
            passed_turns: Vec::new(),
            unresolved: Vec::new(),
            seed_reviews: Vec::new(),
            holes: Vec::new(),
            track_owners: Default::default(),
            people: Vec::new(),
        });
    };
    let event_summary = summary(db, &event)?;
    let owners = track_owners(db, &event.id);
    let plan = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let settings_json: EventSettings = serde_json::from_str::<EventSettings>(&event.settings_json)
        .unwrap_or_default()
        .normalized();
    // D-113: the activity rows use the audit log's mapping, so a track reads
    // as its seed owner and never as a code.
    let records =
        AuditRepo::page(db.conn(), &event.id, 6, None).map_err(|error| error.to_string())?;
    let activity = audit_entries(db, settings, &event.id, records)?
        .into_iter()
        .take(6)
        .map(|entry| ActivityDto {
            id: entry.id.replacen("audit-", "activity-", 1),
            at: entry.at,
            actor: entry.actor,
            action: entry.action,
            subject: entry.subject,
            people: entry.people,
        })
        .collect();
    let seeded = event_summary.tracks > 0;
    let roster_locked = ParticipantRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .iter()
        .any(|participant| participant.membership == Membership::Active);
    let planned = plan.is_some();
    let queue_mode = settings_json.mode == Mode::Queue;
    let mut timeline = vec![
        TimelineStepDto {
            id: "seeds".to_string(),
            label: "Seeds".to_string(),
            caption: format!(
                "{} {}",
                event_summary.tracks,
                if event_summary.tracks == 1 {
                    "track"
                } else {
                    "tracks"
                }
            ),
            state: step_state(seeded, true),
        },
        TimelineStepDto {
            id: "roster".to_string(),
            label: "Participants".to_string(),
            caption: if roster_locked {
                format!("{} active", event_summary.participants)
            } else {
                "Not locked".to_string()
            },
            state: step_state(roster_locked, seeded),
        },
        TimelineStepDto {
            id: "schedule".to_string(),
            label: "Schedule".to_string(),
            caption: plan
                .as_ref()
                .map(|plan| format!("Version {}", plan.version))
                .unwrap_or_else(|| "Not committed".to_string()),
            state: step_state(planned, roster_locked),
        },
        TimelineStepDto {
            id: "rounds".to_string(),
            label: if queue_mode {
                "Batches".to_string()
            } else {
                "Rounds".to_string()
            },
            caption: if queue_mode {
                "Claim-first".to_string()
            } else {
                format!("{} planned", event_summary.total_rounds)
            },
            state: if matches!(event.state, EventState::Active | EventState::Paused) {
                "current"
            } else if matches!(event.state, EventState::Reveal | EventState::Archived) {
                "done"
            } else {
                "next"
            }
            .to_string(),
        },
        TimelineStepDto {
            id: "reveal".to_string(),
            label: "Reveal".to_string(),
            caption: if queue_mode {
                "When the queue ends".to_string()
            } else {
                "After the final round".to_string()
            },
            state: if matches!(event.state, EventState::Reveal | EventState::Archived) {
                "current"
            } else {
                "next"
            }
            .to_string(),
        },
    ];
    if !timeline.iter().any(|step| step.state == "current")
        && let Some(first_next) = timeline.iter_mut().find(|step| step.state == "next")
    {
        first_next.state = "current".to_string();
    }
    let active_assignments =
        AssignmentRepo::list_active(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let missing_seeds = missing_seed_count(
        &ParticipantRepo::list_for_event(db.conn(), &event.id)
            .map_err(|error| error.to_string())?,
        &TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?,
    );
    let next_action = if matches!(event.state, EventState::Reveal | EventState::Archived) {
        None
    } else if matches!(event.state, EventState::Draft) {
        Some(NextActionDto {
            eyebrow: "Next action".to_string(),
            title: if settings_json.mode == Mode::Queue {
                "Open joining".to_string()
            } else {
                "Open Round 1".to_string()
            },
            // D-117: the starter pack is optional, so the step names only the
            // deadline.
            detail: if settings_json.mode == Mode::Queue {
                "Choose when joining closes. During joining, each person sends one first track, their seed.".to_string()
            } else {
                "Set the Round 1 deadline. In Round 1, each person makes a seed.".to_string()
            },
            action_label: if settings_json.mode == Mode::Queue {
                "Set up joining".to_string()
            } else {
                "Set up Round 1".to_string()
            },
            secondary_label: None,
            tone: "attention".to_string(),
        })
    } else if matches!(event.state, EventState::Active) {
        let current_index = event_summary.round.checked_sub(2);
        let turns = current_index
            .map(|index| unresolved_turns(db, &event.id, index))
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_default();
        // A stranded turn is one that no person can take. Opening the next
        // round passes it unchanged, so it is not a dead end (MSW-253).
        let only_stranded = !turns.is_empty()
            && turns
                .iter()
                .all(|turn| turn_is_stranded(db, &event.id, turn));
        let unresolved_here = !turns.is_empty() && !only_stranded;
        if settings_json.mode == Mode::Queue {
            // The queue sends each batch by itself at the release time. The
            // host can send one sooner, but only a batch that makes an offer
            // is a call: right after the start every ready person holds an
            // offer, and a button that sends nothing is a dead end (MSW-279).
            let now = now_secs();
            let offers = swap_engine::queue_wave_preview(db, &event.id, now).unwrap_or(0);
            // The release time is on the queue card in the host's format, so
            // this line does not repeat it in a second format.
            // R1 #8: the batch goes by itself, so this is optional. The UI
            // shows the quiet line and a secondary "Send now".
            (offers > 0).then(|| NextActionDto {
                eyebrow: "Next batch".to_string(),
                title: "Send the next batch now".to_string(),
                detail: format!(
                    "The queue sends each batch by itself at its release time. Send now makes {} sooner.",
                    if offers == 1 {
                        "1 offer".to_string()
                    } else {
                        format!("{offers} offers")
                    },
                ),
                action_label: "Send now".to_string(),
                secondary_label: None,
                tone: "info".to_string(),
            })
        } else if !active_assignments.is_empty() {
            None
        } else if unresolved_here {
            // MSW-213: a turn still has no resolution, so the round is not
            // complete. The queue names the turn and the one control that
            // closes the round waits.
            None
        } else if event_summary.round < event_summary.total_rounds {
            let next_round = if event_summary.round == 0 {
                2
            } else {
                event_summary.round + 1
            };
            Some(NextActionDto {
                eyebrow: "Next action".to_string(),
                title: format!("Open round {next_round}"),
                detail: "Every track in the current round is resolved. Open the next round when you are ready.".to_string(),
                action_label: format!("Open Round {next_round}"),
                secondary_label: None,
                tone: "attention".to_string(),
            })
        } else if event_summary.total_rounds > 0 {
            Some(reveal_next_action(
                !settings.reveal_channel_id.trim().is_empty(),
            ))
        } else {
            None
        }
    } else if matches!(event.state, EventState::Paused) {
        None
    } else if !roster_locked && event_summary.tracks > 0 {
        let missing = missing_seeds;
        Some(NextActionDto {
            eyebrow: "Next action".to_string(),
            // D-122: rounds mode closes Round 1, and joining with it; the
            // queue has no rounds, so it closes joining.
            title: close_label(settings_json.mode).to_string(),
            detail: if settings_json.mode == Mode::Queue {
                if missing == 0 {
                    "All seeds are in. Close joining, then start the queue.".to_string()
                } else {
                    format!(
                        "{} Close joining, then start the queue.",
                        first_tracks_line(event_summary.tracks, missing, settings_json.mode)
                    )
                }
            } else if missing == 0 {
                "All seeds are in. Close Round 1, then build the schedule. This also closes joining."
                    .to_string()
            } else {
                format!(
                    "{} After you close Round 1, a person without one leaves the event and gets one message.",
                    first_tracks_line(event_summary.tracks, missing, settings_json.mode)
                )
            },
            action_label: close_label(settings_json.mode).to_string(),
            secondary_label: None,
            tone: "attention".to_string(),
        })
    } else if !roster_locked {
        // An open seed round owns the next step: the Seeds decision carries
        // the copy action, so no separate next action competes with it.
        if event_summary.seed_round_open {
            None
        } else {
            Some(NextActionDto {
                eyebrow: "Next action".to_string(),
                title: "Invite the first people".to_string(),
                detail: "The event exists. Share the join instructions so people can send one seed track to the bot.".to_string(),
                action_label: if settings_json.mode == Mode::Queue {
                "Set up joining".to_string()
            } else {
                "Set up Round 1".to_string()
            },
                secondary_label: None,
                tone: "info".to_string(),
            })
        }
    } else if settings_json.mode == Mode::Queue {
        // D-122: no expected-tracks number. The queue starts with the tracks
        // that arrived.
        Some(NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Start the queue".to_string(),
            detail: "Joining is closed. Starting the queue sets the claim and edit windows and sends the first batch.".to_string(),
            action_label: "Start queue".to_string(),
            secondary_label: None,
            tone: "attention".to_string(),
        })
    } else if !planned {
        Some(NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Build the schedule".to_string(),
            detail: "The participants are in. Generate the draft schedule and check the matrix before anyone edits.".to_string(),
            action_label: "Open schedule planner".to_string(),
            secondary_label: None,
            tone: "info".to_string(),
        })
    } else {
        Some(NextActionDto {
            eyebrow: "Next action".to_string(),
            title: "Lock the schedule".to_string(),
            detail: "Review the assignment matrix, then lock the plan.".to_string(),
            action_label: "Open schedule planner".to_string(),
            secondary_label: None,
            tone: "attention".to_string(),
        })
    };
    let mut decisions = Vec::new();
    if !roster_locked && event_summary.seed_round_open && missing_seeds > 0 {
        decisions.push(DecisionDto {
            id: "missing-seeds".to_string(),
            kind: "Seeds".to_string(),
            title: format!(
                "{} of {} people sent their first track",
                event_summary.seeded,
                event_summary.seeded + missing_seeds
            ),
            detail: format!(
                "The other {missing_seeds} can still send one until you {}. After that, a person without one leaves the event and gets one message.",
                close_verb(settings_json.mode)
            ),
            due: format!("Before you {}", close_verb(settings_json.mode)),
            action_label: "Review".to_string(),
            assignment_id: None,
            decision_id: None,
            requested_hours: None,
            deadline: None,
            new_deadline: None,
            new_deadline_at: None,
            extensions_used: None,
            due_at: None,
            track_code: None,
            round_no: None,
            can_reoffer: false,
            holder_name: None,
            holder_state: None,
            holder_id: None,
            outage_from: None,
            outage_to: None,
            pass_only: false,
        });
    }
    // MSW-258: a refused seed is a host alert. One card per participant,
    // track, and reason. The card names the reason and the fix, and never the
    // track code. An accepted seed resolves the row, so the card goes. The
    // card lives while the app still takes seeds: the open seed round, or an
    // queue event that accepts late seeds.
    // D-117: late tracks wait for the host only until the close step.
    if !roster_locked
        && event_summary.seed_round_open
        && let Ok(refusals) = swap_db::SeedRefusalRepo::list_open(db.conn(), &event.id)
    {
        for refusal in refusals {
            decisions.push(DecisionDto {
                id: format!("seed-refused-{}-{}", refusal.user_id, refusal.reason_code),
                kind: "Seeds".to_string(),
                title: format!("{} sent a seed that was refused", refusal.display_name),
                detail: format!(
                    "File {}: {} {}",
                    refusal.filename, refusal.reason, refusal.fix
                ),
                due: format!("Before you {}", close_verb(settings_json.mode)),
                action_label: "Review participants".to_string(),
                assignment_id: None,
                decision_id: None,
                requested_hours: None,
                deadline: None,
                new_deadline: None,
                new_deadline_at: None,
                extensions_used: None,
                due_at: Some(refusal.created_at),
                track_code: None,
                round_no: None,
                can_reoffer: false,
                holder_name: Some(refusal.display_name.clone()),
                holder_state: None,
                holder_id: None,
                outage_from: None,
                outage_to: None,
                pass_only: false,
            });
        }
    }
    // A decision from an earlier phase is not a call to action. The reveal
    // closes every open decision; an older backup can still hold one, so the
    // mission never shows a card from a finished event or a closed round.
    if !matches!(event.state, EventState::Reveal | EventState::Archived)
        && let Ok(open) = swap_db::HostDecisionRepo::list_open(db.conn(), &event.id)
    {
        let assignments = AssignmentRepo::list_for_event(db.conn(), &event.id).unwrap_or_default();
        let participants =
            ParticipantRepo::list_for_event(db.conn(), &event.id).unwrap_or_default();
        for decision in open {
            let mut outage_shift = "by the outage length".to_string();
            let mut pass_only = false;
            let assignment = decision
                .assignment_id
                .as_deref()
                .and_then(|id| assignments.iter().find(|assignment| assignment.id == id));
            // A queue turn is not tied to the newest batch: its card stays
            // until the decision closes.
            if settings_json.mode == Mode::Classic
                && assignment.is_some_and(|assignment| assignment.round + 2 < event_summary.round)
            {
                continue;
            }
            let track_code = assignment
                .map(|assignment| assignment.track_code.clone())
                .unwrap_or_default();
            // D-113: the host reads the seed owner, never the code.
            let track = assignment
                .map(|assignment| track_label(&owners, &assignment.track_code))
                .unwrap_or_else(|| "the track".to_string());
            let participant = assignment
                .and_then(|assignment| {
                    participants
                        .iter()
                        .find(|participant| participant.user_id == assignment.participant_id)
                })
                .or_else(|| {
                    decision.id.strip_prefix("restore:").and_then(|user_id| {
                        participants
                            .iter()
                            .find(|participant| participant.user_id == user_id)
                    })
                });
            let mut outage_window: Option<(i64, i64)> = None;
            let (kind, title, detail) = if decision.kind == "extension" {
                (
                    "Extension",
                    format!(
                        "{} asked for {}",
                        participant
                            .map(|participant| participant.display_name.as_str())
                            .unwrap_or("A participant"),
                        match decision.requested_hours.unwrap_or(6) {
                            1 => "1 more hour".to_string(),
                            hours => format!("{hours} more hours"),
                        }
                    ),
                    format!(
                        "{} keeps the person editing it until the host decides. The deadline does not move yet.",
                        capital(&track)
                    ),
                )
            } else if decision.kind == "fill_in" {
                let round_no = assignment
                    .map(|assignment| assignment.round + 2)
                    .unwrap_or(2);
                let next: Vec<String> =
                    fill_in_candidates(db, &event.id, &track_code, round_no, now_secs())
                        .unwrap_or_default()
                        .into_iter()
                        .take(3)
                        .map(|candidate| match candidate.tier {
                            swap_engine::FillInTier::Volunteer => candidate.display_name,
                            swap_engine::FillInTier::ExtraTurn => {
                                format!("{} (extra turn)", candidate.display_name)
                            }
                        })
                        .collect();
                pass_only = next.is_empty()
                    && swap_engine::fill_in_passable(db, &event.id, &track_code, round_no)
                        .unwrap_or(false);
                (
                    "Fill-in",
                    format!("{} needs someone to take it", capital(&track)),
                    if next.is_empty() {
                        if settings_json.mode == Mode::Queue {
                            "No person can take the track now. If you send the next batch, the track passes unchanged.".to_string()
                        } else {
                            "No person can take the track now. If you open the next round, the track passes unchanged.".to_string()
                        }
                    } else {
                        format!("Next eligible: {}.", next.join(", "))
                    },
                )
            } else if decision.kind == "outage" {
                let hold = swap_db::OutageHoldRepo::get(db.conn(), &decision.id)
                    .ok()
                    .flatten();
                let length = hold
                    .as_ref()
                    .map(|hold| outage_length(hold.offline_to - hold.offline_from))
                    .unwrap_or_else(|| "an unknown time".to_string());
                // R3 #4: the rejoin window and its post matter only while
                // people can still join.
                let joining_open = matches!(event.state, EventState::Draft | EventState::Signup);
                outage_window = hold
                    .filter(|_| joining_open)
                    .map(|hold| (hold.offline_from, hold.offline_to));
                outage_shift = length.clone();
                let tracks = swap_engine::outage_held_tracks(db, &event.id, &decision.id)
                    .unwrap_or_default();
                let tracks: Vec<String> = tracks
                    .iter()
                    .map(|code| track_label(&owners, code))
                    .collect();
                let held = match tracks.as_slice() {
                    [] => "No deadline fell inside the window.".to_string(),
                    [one] => format!(
                        "1 deadline passed while the bot was offline: {one}. It is on hold, so nothing expired."
                    ),
                    many => format!(
                        "{} deadlines passed while the bot was offline: {}. They are on hold, so nothing expired.",
                        many.len(),
                        many.join(", ")
                    ),
                };
                // The messages that never left the bot, one line per person
                // (MSW-270). A queued offer is re-offered, not counted as
                // expired.
                let undelivered = swap_db::OutageUndeliveredRepo::list(db.conn(), &decision.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|record| record.line)
                    .collect::<Vec<_>>();
                let messages = if !joining_open {
                    if undelivered.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "These messages did not leave the bot: {}. A queued offer is offered again with a new claim window.",
                            undelivered.join("; ")
                        )
                    }
                } else if undelivered.is_empty() {
                    "People whose join command never reached the bot cannot be listed. Post in the announcement channel: anyone who ran /swap join in the outage window runs it again."
                        .to_string()
                } else {
                    format!(
                        "These messages did not leave the bot: {}. A queued offer is offered again with a new claim window. Post in the announcement channel: anyone who ran /swap join in the outage window runs it again.",
                        undelivered.join("; ")
                    )
                };
                (
                    "Outage",
                    format!("The bot was offline for {length}"),
                    format!(
                        "{held} Extend {length} gives the time back, and the bot tells each person editing the new deadline. {messages}"
                    )
                    .trim_end()
                    .to_string(),
                )
            } else if decision.kind == "restore" {
                (
                    "Restore",
                    format!(
                        "{} asked to come back",
                        participant
                            .map(|participant| participant.display_name.as_str())
                            .unwrap_or("A person")
                    ),
                    "Restore puts the person back in the event. Decline closes the ask. The person reads one message either way.".to_string(),
                )
            } else if decision.kind == "expiry" {
                (
                    "Expiry",
                    format!(
                        "{} did not claim {track}",
                        participant
                            .map(|participant| participant.display_name.as_str())
                            .unwrap_or("A participant")
                    ),
                    "They can still get this track later. Close this old alert.".to_string(),
                )
            } else {
                (
                    "Deadline",
                    format!(
                        "{} missed the deadline for {track}",
                        participant
                            .map(|participant| participant.display_name.as_str())
                            .unwrap_or("A participant")
                    ),
                    if settings_json.mode == Mode::Queue {
                        "The track stays with the person editing it until you choose. Mark missed: it goes back to the queue."
                    } else {
                        "The track stays with the person editing it until you choose. Mark missed: the host decides what happens next."
                    }
                    .to_string(),
                )
            };
            // The welcome-back card became due when the bot came back.
            let due_at = if decision.kind == "outage" {
                Some(decision.created_at)
            } else {
                assignment.and_then(|assignment| assignment.due_at)
            };
            let hours = decision.requested_hours.unwrap_or(6);
            let deadline = due_at.map(|at| format_local_time(at, &settings.timezone));
            let paused = event.state == EventState::Paused;
            let new_deadline_at = if paused {
                None
            } else {
                due_at.map(|at| at.max(now_secs()) + hours * 3_600)
            };
            let new_deadline = new_deadline_at.map(|at| format_local_time(at, &settings.timezone));
            let extensions_used = assignment
                .and_then(|assignment| DeadlineRepo::get(db.conn(), &assignment.id).ok().flatten())
                .map(|deadline| deadline.extension_count);
            let holder_name = participant.map(|person| person.display_name.clone());
            let holder_state =
                assignment.map(|assignment| assignment_state_label(assignment.status).to_string());
            decisions.push(DecisionDto {
                id: format!("host-{}", decision.id),
                kind: kind.to_string(),
                title,
                detail,
                due: "Awaiting host".to_string(),
                // The outage card names its one action with the length.
                action_label: if decision.kind == "outage" {
                    format!("Extend {outage_shift}")
                } else {
                    "Review".to_string()
                },
                assignment_id: decision.assignment_id.clone(),
                decision_id: Some(decision.id),
                requested_hours: decision.requested_hours,
                deadline,
                new_deadline,
                new_deadline_at,
                extensions_used,
                due_at,
                track_code: assignment.map(|assignment| assignment.track_code.clone()),
                round_no: assignment.map(|assignment| assignment.round + 2),
                // D-118: a re-offer is the engine's last resort, never a host card.
                can_reoffer: false,
                holder_name,
                holder_state,
                holder_id: participant.map(|person| person.user_id.clone()),
                pass_only,
                outage_from: outage_window.map(|(from, _)| from),
                outage_to: outage_window.map(|(_, to)| to),
            });
        }
    }
    let mut facts = vec![
        EventFactDto {
            label: "Mode".to_string(),
            // The two names the host chose on the setup card (MSW-238).
            value: match settings_json.mode {
                Mode::Classic => "Rounds".to_string(),
                Mode::Queue => "Queue".to_string(),
            },
        },
        EventFactDto {
            label: "People".to_string(),
            value: if roster_locked && event_summary.fill_ins > 0 {
                format!(
                    "{} active, including {} without a seed",
                    event_summary.participants, event_summary.fill_ins
                )
            } else if roster_locked {
                format!("{} active", event_summary.participants)
            } else {
                format!("{} signed up", event_summary.participants)
            },
        },
        EventFactDto {
            label: "Tracks".to_string(),
            value: if event_summary.tracks == 1 {
                "1 track".to_string()
            } else {
                format!("{} tracks", event_summary.tracks)
            },
        },
        EventFactDto {
            label: "Round length".to_string(),
            value: {
                let hours = |secs: i64| {
                    let count = secs / 3600;
                    if count == 1 {
                        "1 hour".to_string()
                    } else {
                        format!("{count} hours")
                    }
                };
                if settings_json.round_window_secs == settings_json.final_round_secs() {
                    hours(settings_json.round_window_secs)
                } else {
                    format!(
                        "{} · final round {}",
                        hours(settings_json.round_window_secs),
                        hours(settings_json.final_round_secs())
                    )
                }
            },
        },
        EventFactDto {
            label: "Timezone".to_string(),
            value: settings_json
                .host_timezone
                .clone()
                .unwrap_or_else(|| settings.timezone.clone()),
        },
        EventFactDto {
            label: "Audio previews".to_string(),
            value: match audio.origin.as_str() {
                // R3 #10: plain words, not the install detail.
                "bundled" => "Built into the app".to_string(),
                "path" => "From this computer".to_string(),
                _ => "Off: no previews".to_string(),
            },
        },
    ];
    // Every track the next round waits on, not only the fill-ins: each open
    // assignment with its holder, and late or its due time.
    if settings_json.mode == Mode::Classic {
        let participants =
            ParticipantRepo::list_for_event(db.conn(), &event.id).unwrap_or_default();
        let mut open = AssignmentRepo::list_active(db.conn(), &event.id).unwrap_or_default();
        open.sort_by(|left, right| left.track_code.cmp(&right.track_code));
        let waits: Vec<String> = open
            .iter()
            .map(|assignment| {
                let name = participants
                    .iter()
                    .find(|participant| participant.user_id == assignment.participant_id)
                    .map(|participant| participant.display_name.as_str())
                    .unwrap_or("a fill-in");
                let when = if assignment.status == AssignmentStatus::Overdue {
                    "late".to_string()
                } else {
                    assignment
                        .due_at
                        // A narrow card must not break the date in two.
                        .map(|at| {
                            format!(
                                "due {}",
                                format_local_time(
                                    at,
                                    settings_json
                                        .host_timezone
                                        .as_deref()
                                        .unwrap_or(&settings.timezone),
                                )
                                .replace(' ', "\u{a0}")
                            )
                        })
                        .unwrap_or_else(|| "due with the round".to_string())
                };
                format!(
                    "{} ({name}, {when})",
                    capital(&track_label(&owners, &assignment.track_code))
                )
            })
            .collect();
        if !waits.is_empty() {
            let total = waits.len();
            let mut value = waits.into_iter().take(3).collect::<Vec<_>>().join("; ");
            if total > 3 {
                value.push_str(&format!(" and {} more", total - 3));
            }
            facts.push(EventFactDto {
                label: "Next round waits on".to_string(),
                value,
            });
        }
    }
    if settings_json.mode == Mode::Queue {
        facts.retain(|fact| fact.label != "Round length");
        // D-122: no expected-tracks fact; the Tracks fact is the live count.
        facts.insert(
            3,
            EventFactDto {
                label: "Claim cap".to_string(),
                value: settings_json
                    .queue_claims_per_participant
                    .map(|claims| claims.to_string())
                    .unwrap_or_else(|| "From the participants".to_string()),
            },
        );
        let (first_wave, second_wave) = queue_release_wall_times(&settings_json);
        facts.insert(
            4,
            EventFactDto {
                label: "Release".to_string(),
                value: format!(
                    "{} and {} {}, two batches",
                    first_wave,
                    second_wave,
                    settings_json.host_timezone.as_deref().unwrap_or("UTC")
                ),
            },
        );
    }
    let late_seeds = pending_late_seeds(db, &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|seed| late_seed_dto(db, seed, now_secs()))
        .collect::<Result<Vec<_>, _>>()?;
    let queue_overview = if settings_json.mode == Mode::Queue {
        let coverage = queue_coverage(db, &event.id).map_err(|error| error.to_string())?;
        let release = next_queue_release(db, &event.id, now_secs()).ok();
        // D-124: the page knows when the queue is done, so it never says a
        // batch is next after the last turn.
        let stopped = queue_phase(db, &event.id, now_secs()).map_err(|error| error.to_string())?
            == QueuePhase::Stopped;
        let active_turns =
            AssignmentRepo::list_active(db.conn(), &event.id).map_err(|error| error.to_string())?;
        // D-126: a stopped queue with a turn still open is not done. The
        // engine's reveal gate refuses that state, so the card must not say
        // "the reveal is ready".
        let done = queue_done(db, &event.id, now_secs()).map_err(|error| error.to_string())?;
        // D-125: the stop confirmation names what stops. The list is empty
        // once the queue is done, so the action never reads "0 tracks".
        let tracks_out = queue_tracks_out(db, &event.id, now_secs())
            .map_err(|error| error.to_string())?
            .len();
        // D-126: the title deadline stays on Mission control after a stop.
        let titles_due_at =
            queue_title_deadline(db, &event.id).map_err(|error| error.to_string())?;
        let titles_passed = queue_title_window_passed(db, &event.id, now_secs())
            .map_err(|error| error.to_string())?;
        let mut counts: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for gap in &coverage.gaps {
            *counts.entry(gap.reason.clone()).or_default() += 1;
        }
        Some(QueueOverviewDto {
            tracks: coverage.tracks,
            people: coverage.participants,
            exposed_pairs: coverage.exposed_pairs,
            possible_pairs: coverage.possible_pairs,
            offered_pairs: coverage.offered_pairs,
            claimed_handoffs: coverage.claimed_handoffs,
            target_handoffs: coverage.target_handoffs,
            waiting_claims: coverage.waiting_claims,
            ready_now: swap_engine::queue_wave_preview(db, &event.id, now_secs()).unwrap_or(0),
            paused: swap_engine::counts::paused(
                &ParticipantRepo::list_for_event(db.conn(), &event.id)
                    .map_err(|error| error.to_string())?,
            ),
            gap_count: coverage.gaps.len(),
            gap_reasons: counts
                .into_iter()
                .map(|(reason, count)| GapReasonDto { reason, count })
                .collect(),
            gaps: coverage
                .gaps
                .iter()
                .take(50)
                .map(|gap| QueueGapDto {
                    track_code: gap.track_code.clone(),
                    participant_id: gap.participant_id.clone(),
                    reason: gap.reason.clone(),
                })
                .collect(),
            next_wave: release.map(|release| release.batch).unwrap_or(0),
            next_release_at: release.map(|release| release.next_at).unwrap_or(0),
            done,
            stopped,
            open_turns: active_turns.len(),
            titles_due_at,
            titles_passed,
            tracks_out,
        })
    } else {
        None
    };
    let rounds = round_rows(db, &event, &event_summary)?;
    let unresolved = if settings_json.mode == Mode::Classic {
        event_summary
            .round
            .checked_sub(2)
            .filter(|_| {
                matches!(
                    event.state,
                    EventState::Active | EventState::Paused | EventState::Signup
                )
            })
            .map(|index| unresolved_dtos(db, &event.id, index))
            .transpose()?
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut passed: Vec<(u32, String)> = swap_engine::host_passed_slots(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .collect();
    passed.sort();
    let passed_turns = passed
        .into_iter()
        .map(|(round, track_code)| PassedTurnDto { round, track_code })
        .collect();
    let seed_reviews = seed_reviews(db, &event.id)?;
    let people = ParticipantRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|participant| participant.display_name)
        .collect();
    // A person who left leaves a gap with no assignment row (D-051), so no
    // unfinished turn and no gap cell can name it (MSW-259).
    let holes = if settings_json.mode == Mode::Classic && event_summary.round >= 2 {
        left_holes(db, &event.id, event_summary.round)?
    } else {
        Vec::new()
    };
    let open_round = RoundRepo::open_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .is_some();
    Ok(MissionControlDto {
        first_run: false,
        event: Some(event_summary),
        bot: bot_health(settings, true, gateway.as_ref()),
        writer,
        next_action,
        decisions,
        activity,
        timeline,
        facts,
        join: JoinInfoDto {
            formats: settings_json.track_extensions(),
            max_file_mib: settings_json.max_file_bytes / (1024 * 1024),
        },
        late_seeds,
        queue_overview,
        open_round,
        rounds,
        audio,
        passed_turns,
        unresolved,
        seed_reviews,
        holes,
        track_owners: owners,
        people,
    })
}

/// The open starter pack review marks of one event (MSW-124).
pub(super) fn seed_reviews(db: &Db, event_id: &str) -> Result<Vec<SeedReviewDto>, String> {
    // D-125: after the first step closes, the ask is disabled and names the
    // step that the host must reopen. Once the queue or the schedule starts,
    // that step has no reopen control, so the reason names the controls that
    // exist: keep the seed, or remove the person.
    let event = EventRepo::get(db.conn(), event_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "there is no event".to_string())?;
    // D-127: a paused signup is still the seed round, so it is not started.
    let paused_signup = event.state == EventState::Paused
        && RoundRepo::get(db.conn(), event_id, 1)
            .map_err(|error| error.to_string())?
            .is_some_and(|round| round.status == RoundStatus::Open);
    let started =
        event.state == EventState::Active || (event.state == EventState::Paused && !paused_signup);
    let blocked = if started {
        let queue = serde_json::from_str::<EventSettings>(&event.settings_json)
            .map(|settings| settings.mode)
            .unwrap_or(Mode::Classic)
            == Mode::Queue;
        Some(if queue {
            "The queue has started. Keep the seed, or remove them from the swap.".to_string()
        } else {
            "The schedule has started. Keep the seed, or remove them from the swap.".to_string()
        })
    } else {
        swap_engine::seed_review::resend_blocked_reason(db, event_id, now_secs())
            .map_err(|error| error.to_string())?
    };
    Ok(swap_engine::seed_reviews(db, event_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|review| SeedReviewDto {
            track_code: review.track_code,
            display_name: review.display_name,
            reasons: review.reasons,
            fix: review.fix,
            flagged_at: review.flagged_at,
            resend_blocked_reason: blocked.clone(),
        })
        .collect())
}

/// The holes of one round that no assignment row carries. Only a person who
/// left reaches this list (D-051); every other hole has a row for the fill-in
/// card to fill.
fn left_holes(db: &Db, event_id: &str, round_no: u32) -> Result<Vec<HoleDto>, String> {
    let holes =
        swap_engine::left_holes(db, event_id, round_no).map_err(|error| error.to_string())?;
    if holes.is_empty() {
        return Ok(Vec::new());
    }
    let participants =
        ParticipantRepo::list_for_event(db.conn(), event_id).map_err(|error| error.to_string())?;
    Ok(holes
        .into_iter()
        .map(|hole| HoleDto {
            display_name: participants
                .iter()
                .find(|participant| participant.user_id == hole.participant_id)
                .map(|participant| participant.display_name.clone())
                .unwrap_or_else(|| "a person who left".to_string()),
            round_no: hole.round_no,
            track_code: hole.track_code,
            participant_id: hole.participant_id,
            reason: "the person left".to_string(),
        })
        .collect())
}

/// Build the round pattern rows. R1 is the seed round. Exchange rounds are
/// R2..RN; the engine stores them as zero-based assignment rounds.
fn round_rows(
    db: &Db,
    event: &EventRecord,
    event_summary: &EventSummaryDto,
) -> Result<Vec<RoundRowDto>, String> {
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    if tracks.is_empty() || settings.mode == Mode::Queue {
        return Ok(Vec::new());
    }
    let seed_round = RoundRepo::get(db.conn(), &event.id, 1).map_err(|error| error.to_string())?;
    let mut rows = vec![RoundRowDto {
        round: 1,
        kind: "seed".to_string(),
        state: if event_summary.seed_round_open {
            "current"
        } else {
            "done"
        }
        .to_string(),
        deadline_at: seed_round.and_then(|round| round.deadline_at),
        cells: tracks.iter().map(|_| "submitted".to_string()).collect(),
        track_codes: tracks.iter().map(|track| track.code.clone()).collect(),
        late: 0,
    }];
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let late_turns =
        AssignmentRepo::late_ids(db.conn(), &event.id).map_err(|error| error.to_string())?;
    // One pass for every exchange round: the per-round call reloaded the plan,
    // the assignments, and the passed slots inside the loop (MSW-261).
    let round_indexes: Vec<u32> = (0..event_summary.exchange_rounds).collect();
    let unresolved_by_round =
        unresolved_turns_for_rounds(db, &event.id, &round_indexes).unwrap_or_default();
    for index in 0..event_summary.exchange_rounds {
        let round_no = index + 2;
        let cells: Vec<String> = tracks
            .iter()
            .map(|track| {
                let latest = assignments
                    .iter()
                    .filter(|assignment| {
                        assignment.round == index && assignment.track_code == track.code
                    })
                    .max_by_key(|assignment| assignment.created_at);
                match latest.map(|assignment| assignment.status) {
                    None => "planned",
                    Some(AssignmentStatus::Submitted) => "submitted",
                    Some(AssignmentStatus::Claimed) | Some(AssignmentStatus::Overdue) => "working",
                    Some(AssignmentStatus::Offered) => "offered",
                    Some(_) => "gap",
                }
                .to_string()
            })
            .collect();
        let opened = cells.iter().any(|cell| cell != "planned");
        let resolved = opened
            && unresolved_by_round
                .get(&index)
                .is_none_or(|turns| turns.is_empty())
            && cells
                .iter()
                .all(|cell| cell == "submitted" || cell == "gap");
        let record =
            RoundRepo::get(db.conn(), &event.id, round_no).map_err(|error| error.to_string())?;
        // The round row is the truth. An open round with no offers has no
        // assignment cells, but it is still the current round.
        let state = match record.as_ref().map(|round| round.status) {
            Some(RoundStatus::Open) => "current",
            Some(RoundStatus::Closed | RoundStatus::Cancelled) => "done",
            _ if !opened => "planned",
            _ if resolved
                && (round_no < event_summary.round
                    || matches!(event.state, EventState::Reveal | EventState::Archived)) =>
            {
                "done"
            }
            _ => "current",
        };
        let deadline_at = record.and_then(|round| round.deadline_at);
        rows.push(RoundRowDto {
            round: round_no,
            kind: "exchange".to_string(),
            state: state.to_string(),
            deadline_at,
            cells,
            track_codes: tracks.iter().map(|track| track.code.clone()).collect(),
            late: assignments
                .iter()
                .filter(|assignment| {
                    assignment.round == index
                        && assignment.status == AssignmentStatus::Submitted
                        && late_turns.contains(&assignment.id)
                })
                .count() as u32,
        });
    }
    Ok(rows)
}

/// Signed-up participants without a seed. Dedicated fill-ins never need one.
pub(super) fn missing_seed_count(
    participants: &[swap_db::ParticipantRecord],
    tracks: &[swap_db::TrackRecord],
) -> usize {
    participants
        .iter()
        .filter(|participant| {
            participant.role == Role::Participant
                && matches!(
                    participant.membership,
                    Membership::SignedUp | Membership::Seeded | Membership::Active
                )
                && !tracks
                    .iter()
                    .any(|track| track.owner_id == participant.user_id)
        })
        .count()
}

fn step_state(done: bool, prerequisite: bool) -> String {
    if done {
        "done".to_string()
    } else if prerequisite {
        "current".to_string()
    } else {
        "next".to_string()
    }
}

fn bot_health(
    settings: &SettingsDto,
    has_event: bool,
    gateway: Option<&swap_discord::GatewayHealth>,
) -> BotHealthDto {
    if !settings.bot_configured {
        BotHealthDto {
            status: "Not configured".to_string(),
            label: "No bot connected".to_string(),
            detail: "Connect a bot key to send offers and collect files.".to_string(),
            last_seen: None,
        }
    } else if let Some(health) = gateway {
        let (status, detail) = match health.state {
            swap_discord::GatewayState::Online => (
                "Online",
                "Connected to Discord. Offers and receipts can leave the outbox.",
            ),
            swap_discord::GatewayState::Starting => (
                "Connecting",
                health
                    .last_error
                    .as_deref()
                    .unwrap_or("Starting the gateway."),
            ),
            swap_discord::GatewayState::Reconnecting => (
                "Reconnecting",
                health
                    .last_error
                    .as_deref()
                    .unwrap_or("Trying to reach Discord."),
            ),
            swap_discord::GatewayState::Failed => (
                "Offline",
                health
                    .last_error
                    .as_deref()
                    .unwrap_or("The gateway failed."),
            ),
            swap_discord::GatewayState::Stopped => ("Offline", "The gateway is stopped."),
        };
        BotHealthDto {
            status: status.to_string(),
            label: if settings.bot_identity.is_empty() {
                "Monsquaz Bot".to_string()
            } else {
                settings.bot_identity.clone()
            },
            detail: detail.to_string(),
            last_seen: health
                .connected_at
                .map(|at| format_local_time(at, &settings.timezone)),
        }
    } else if has_event {
        BotHealthDto {
            status: "Offline".to_string(),
            label: if settings.bot_identity.is_empty() {
                "Monsquaz Bot".to_string()
            } else {
                settings.bot_identity.clone()
            },
            detail: "The gateway is not running. Start the bot to send offers.".to_string(),
            last_seen: None,
        }
    } else {
        BotHealthDto {
            status: "Offline".to_string(),
            label: "Monsquaz Bot".to_string(),
            detail: "The gateway is not running. Start the bot when the event opens.".to_string(),
            last_seen: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::tests::{seed_person, seed_track, synthetic_event, test_db};
    use crate::host::{
        AUDIT_PAGE_SIZE, EventDraftDto, RevealShowVersionDto, SettingsDto, audit_log, audit_page,
        create_host_event, current_event, default_draft, generate_host_plan, lock_host_roster,
        now_secs, people_data, start_host_event_with_channel, track_label, track_owners,
    };
    use std::fs;

    use swap_core::{EventState, Membership, Role};
    use swap_db::{AssignmentRepo, AuditRepo, Db, EventRepo, MetaRepo, ParticipantRepo};
    use swap_engine::{
        EventSettings, Mode, dispatch_queue_wave, handover_sheet, lock_roster, open_round,
        open_seed_round, queue_coverage, start_queue_event,
    };

    #[test]
    fn the_reveal_estimate_recomputes_from_the_current_phase() {
        let day = 86_400;
        // 11 exchange rounds: 10 normal windows and one final window.
        let span = 10 * day + 2 * day;
        assert_eq!(
            reveal_estimate("seed-complete", 1_000, 0, 11, None, None, day, 2 * day,),
            Some(1_000 + span)
        );
        assert_eq!(
            reveal_estimate(
                "exchange-round",
                1_000,
                3,
                11,
                Some(5_000),
                None,
                day,
                2 * day,
            ),
            Some(5_000 + 10 * day)
        );
        assert_eq!(
            reveal_estimate("between-rounds", 1_000, 3, 11, None, None, day, 2 * day,),
            Some(1_000 + 10 * day)
        );
        assert_eq!(
            reveal_estimate("paused", 1_000, 3, 11, Some(5_000), None, day, 2 * day),
            None
        );
    }

    #[test]
    fn the_phase_names_the_gap_after_the_seed_round() {
        assert_eq!(
            event_phase(EventState::ScheduleReview, false, true, 0, 11, false),
            ("seed-complete", Some(2))
        );
        assert_eq!(
            event_phase(EventState::Active, false, true, 0, 11, false),
            ("between-rounds", Some(2))
        );
        assert_eq!(
            event_phase(EventState::Active, false, true, 2, 11, true),
            ("exchange-round", None)
        );
        assert_eq!(
            event_phase(EventState::Active, false, true, 11, 11, false),
            ("rounds-complete", None)
        );
        assert_eq!(
            event_phase(EventState::Signup, true, true, 0, 5, false),
            ("seed-round", None)
        );
        assert_eq!(
            event_phase(EventState::Draft, false, false, 0, 0, false),
            ("setup", None)
        );
    }

    // MSW-113: the phase label says Paused whether a round is open or not.
    #[test]
    fn the_phase_says_paused_for_a_paused_event() {
        assert_eq!(
            event_phase(EventState::Paused, true, true, 0, 5, true),
            ("paused", None)
        );
        assert_eq!(
            event_phase(EventState::Paused, false, true, 2, 11, true),
            ("paused", None)
        );
    }

    #[test]
    fn the_bot_health_uses_the_gateway_state() {
        let settings = SettingsDto {
            bot_configured: true,
            ..SettingsDto::default()
        };
        let online = swap_discord::GatewayHealth {
            state: swap_discord::GatewayState::Online,
            attempt: 0,
            last_error: None,
            connected_at: Some(1_700_000_000),
            last_event_at: None,
            handler_errors: 0,
        };
        assert_eq!(bot_health(&settings, true, Some(&online)).status, "Online");
        let reconnecting = swap_discord::GatewayHealth {
            state: swap_discord::GatewayState::Reconnecting,
            attempt: 3,
            last_error: Some("Discord timed out".to_string()),
            connected_at: None,
            last_event_at: None,
            handler_errors: 0,
        };
        let dto = bot_health(&settings, true, Some(&reconnecting));
        assert_eq!(dto.status, "Reconnecting");
        assert_eq!(dto.detail, "Discord timed out");
        assert_eq!(bot_health(&settings, true, None).status, "Offline");
    }

    // scenario: File bytes never cross the IPC boundary
    #[test]
    fn the_reveal_version_dto_carries_only_an_opaque_file_id() {
        let dto = RevealShowVersionDto {
            version: 2,
            holder_id: "u1".to_string(),
            holder_name: "Mira".to_string(),
            role: "edit".to_string(),
            round: Some(1),
            file_id: "00112233445566778899aabbccddeeff".to_string(),
            extension: "it".to_string(),
            created_at: 1_700_000_000,
            playable: true,
            final_version: false,
            extra_material: false,
            late: false,
            summary: Some(swap_engine::ChangeSummary {
                length: Some("3:04".to_string()),
                change: Some("1 sample added".to_string()),
                new_names: vec!["Riser".to_string()],
                summarised: true,
            }),
        };
        let json = serde_json::to_value(&dto).unwrap();
        let object = json.as_object().unwrap();

        assert_eq!(object["fileId"], "00112233445566778899aabbccddeeff");
        // The summary is words and names, never bytes or a path.
        assert_eq!(object["summary"]["newNames"][0], "Riser");
        assert_eq!(object["summary"]["length"], "3:04");
        for forbidden in [
            "bytes",
            "storagePath",
            "storage_path",
            "sha256",
            "path",
            "url",
        ] {
            assert!(!object.contains_key(forbidden), "{forbidden}: {json}");
        }
        let encoded = json.to_string();
        assert!(!encoded.contains("/home"), "{encoded}");
        assert!(!encoded.contains("files/"), "{encoded}");
    }

    // scenario: A queue event names joining, not a seed deadline
    #[test]
    fn a_queue_draft_names_joining_not_a_seed_deadline() {
        let (db, directory) = test_db("queue-draft-joining");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Queue Draft".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let action = mission.next_action.expect("a draft has a next action");
        assert_eq!(action.title, "Open joining");
        assert!(
            action.detail.starts_with("Choose when joining closes."),
            "{}",
            action.detail
        );
        assert!(!action.detail.to_lowercase().contains("seed deadline"));
        drop(db);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_active_queue_event_offers_the_next_wave_as_its_call() {
        let (db, directory) = test_db("queue-next-call");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Queue Call".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        for index in 0..4 {
            let id = format!("u-{index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &format!("Person {index:02}"));
            seed_track(&db, &created.id, &code, &id);
            // The seed file, so a claim can hand the track on.
            let blob = store
                .store(format!("IMPM-seed-{index}").as_bytes())
                .unwrap();
            swap_db::FileRepo::insert(
                db.conn(),
                &swap_db::FileRecord {
                    id: format!("{}:{code}:1", created.id),
                    event_id: created.id.clone(),
                    track_code: code.clone(),
                    version: 1,
                    holder_id: id.clone(),
                    sha256: blob.sha256.clone(),
                    size: blob.size,
                    extension: "it".to_string(),
                    storage_path: blob.relative_path.clone(),
                    original_sha256: Some(blob.sha256.clone()),
                    original_storage_path: Some(blob.relative_path.clone()),
                    audio_verified: false,
                    scrub_summary_json: "{}".to_string(),
                    created_at: 100,
                    source: "participant".to_string(),
                    basis_version: None,
                    extra_material: false,
                },
            )
            .unwrap();
        }
        lock_host_roster(&db).unwrap();
        start_host_event_with_channel(&db, None, false).unwrap();

        // The start sent the first batch, so every ready person holds an
        // offer. A call to send a batch that would send nothing is a dead end:
        // the queue makes no such call (MSW-279).
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        // The start sent batch 1, so the card names batch 2.
        assert_eq!(
            mission
                .queue_overview
                .as_ref()
                .map(|overview| overview.next_wave),
            Some(2)
        );
        assert!(
            mission.next_action.is_none(),
            "{:?}",
            mission.next_action.map(|action| action.title)
        );

        // Three of four people finish their turns. Each of them has two
        // tracks that are not their own and not seen; at most one of those is
        // still held, so a batch now makes an offer whatever the first batch
        // was. The call says so, and says that each batch goes by itself.
        let event_id = created.id.clone();
        let now = now_secs();
        let active = swap_db::AssignmentRepo::list_active(db.conn(), &event_id).unwrap();
        for (index, turn) in active.iter().take(3).enumerate() {
            swap_engine::claim(&db, &store, &event_id, &turn.id, &turn.participant_id, now)
                .unwrap();
            swap_engine::submit(
                &db,
                &store,
                &swap_engine::PassthroughPreparer,
                &swap_engine::SubmitRequest {
                    event_id: &event_id,
                    user_id: &turn.participant_id,
                    filename: "edit.it",
                    bytes: format!("IMPM-edit-{index}").as_bytes(),
                },
                now,
            )
            .unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let action = mission.next_action.expect("the queue has a next call");
        assert_eq!(action.action_label, "Send now");
        assert!(
            action.detail.contains("Send now makes "),
            "{}",
            action.detail
        );
        assert!(action.detail.contains("by itself"), "{}", action.detail);
        assert!(!action.title.to_lowercase().contains("round"));
        assert!(!action.detail.to_lowercase().contains("round"));

        let round_word = |value: &str| value.to_lowercase().contains("round");
        for step in &mission.timeline {
            assert!(!round_word(&step.label), "{}", step.label);
            assert!(!round_word(&step.caption), "{}", step.caption);
        }
        for fact in &mission.facts {
            assert!(!round_word(&fact.label), "{}", fact.label);
            assert!(!round_word(&fact.value), "{}", fact.value);
        }

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // D-124: a long queue opens more waves than the tracks-derived exchange
    // count. The phase must not claim Reveal while a turn is still out.
    #[test]
    fn a_long_queue_is_not_shown_as_reveal() {
        let (db, directory) = test_db("queue-long-phase");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Long Queue".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id.clone();
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        for index in 0..4 {
            let id = format!("u-{index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &event_id, &id, &format!("Person {index:02}"));
            seed_track(&db, &event_id, &code, &id);
            let blob = store
                .store(format!("IMPM-seed-{index}").as_bytes())
                .unwrap();
            swap_db::FileRepo::insert(
                db.conn(),
                &swap_db::FileRecord {
                    id: format!("{event_id}:{code}:1"),
                    event_id: event_id.clone(),
                    track_code: code.clone(),
                    version: 1,
                    holder_id: id.clone(),
                    sha256: blob.sha256.clone(),
                    size: blob.size,
                    extension: "it".to_string(),
                    storage_path: blob.relative_path.clone(),
                    original_sha256: Some(blob.sha256.clone()),
                    original_storage_path: Some(blob.relative_path.clone()),
                    audio_verified: false,
                    scrub_summary_json: "{}".to_string(),
                    created_at: 100,
                    source: "participant".to_string(),
                    basis_version: None,
                    extra_material: false,
                },
            )
            .unwrap();
        }
        lock_host_roster(&db).unwrap();
        start_host_event_with_channel(&db, None, false).unwrap();

        let skipper = "u-00";
        let now = now_secs();
        // Four waves: the skipper never claims, so a turn is still out after
        // the assignment count passes the tracks-derived round count.
        for wave in 0..4 {
            let active = swap_db::AssignmentRepo::list_active(db.conn(), &event_id).unwrap();
            for turn in &active {
                if turn.participant_id == skipper {
                    swap_engine::skip(&db, &event_id, skipper, now + i64::from(wave) * 10).unwrap();
                } else {
                    swap_engine::claim(
                        &db,
                        &store,
                        &event_id,
                        &turn.id,
                        &turn.participant_id,
                        now + i64::from(wave) * 10,
                    )
                    .unwrap();
                    swap_engine::submit(
                        &db,
                        &store,
                        &swap_engine::PassthroughPreparer,
                        &swap_engine::SubmitRequest {
                            event_id: &event_id,
                            user_id: &turn.participant_id,
                            filename: "edit.it",
                            bytes: format!("IMPM-edit-{wave}-{}", turn.participant_id).as_bytes(),
                        },
                        now + i64::from(wave) * 10,
                    )
                    .unwrap();
                }
            }
            if wave < 3 {
                swap_engine::dispatch_queue_wave(&db, &event_id, now + i64::from(wave) * 10 + 1)
                    .unwrap();
            }
        }
        // The fourth wave left the skipper's offer, and the skipper skipped it.
        for turn in swap_db::AssignmentRepo::list_active(db.conn(), &event_id).unwrap() {
            if turn.participant_id == skipper {
                swap_engine::skip(&db, &event_id, skipper, now + 100).unwrap();
            }
        }
        let event = EventRepo::get(db.conn(), &event_id).unwrap().unwrap();
        let summary = summary(&db, &event).unwrap();
        assert!(
            !swap_engine::queue_done(&db, &event_id, now + 200).unwrap(),
            "the skipper can still take a turn"
        );
        assert_eq!(summary.phase, "exchange-round");
        assert!(!summary.phase.contains("reveal"));
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_mission_payload_carries_the_bot_lock_holder() {
        let (db, directory) = test_db("mission-writer");
        let lock = swap_db::writer::WriterLock {
            machine_id: "other-machine".to_string(),
            heartbeat_at: 1_800_000_000,
            epoch: 0,
        };
        let writer =
            crate::backup_host::writer_dto(swap_db::writer::WriterState::Foreign(lock), None, None);
        let mission = mission_control_with_health(
            &db,
            &SettingsDto::default(),
            None,
            Some(writer),
            crate::audio::AudioStatusDto::missing_for_test(),
        )
        .unwrap();
        let json = serde_json::to_value(mission).unwrap();
        // The shell pill reads this before the Backups card has mounted.
        assert_eq!(json["writer"]["state"], "foreign");
        assert_eq!(json["writer"]["heartbeatAt"], 1_800_000_000);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_first_run_payload_matches_the_ui_contract() {
        let (db, directory) = test_db("first-run");
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let json = serde_json::to_value(mission).unwrap();
        assert_eq!(json["firstRun"], true);
        assert_eq!(json["event"], serde_json::Value::Null);
        assert_eq!(json["bot"]["status"], "Not configured");
        assert!(json["decisions"].as_array().unwrap().is_empty());
        assert!(json["timeline"].as_array().unwrap().is_empty());
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: Mission control leads to the reveal after the last round
    #[test]
    fn the_reveal_next_action_needs_a_mapped_reveal_channel() {
        let reveal = reveal_next_action(true);
        assert_eq!(reveal.action_label, "Reveal event");
        let unmapped = reveal_next_action(false);
        assert_eq!(unmapped.action_label, "Map the reveal channel");
        assert!(
            unmapped
                .detail
                .contains("Map the reveal channel before you reveal")
        );
    }

    #[test]
    fn mission_control_and_audit_log_follow_the_created_event() {
        let (db, directory) = test_db("mission");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Live Mission".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();

        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(!mission.first_run);
        let summary = mission.event.as_ref().unwrap();
        assert_eq!(summary.id, created.id);
        assert_eq!(summary.name, "Live Mission");
        assert_eq!(mission.timeline.len(), 5);
        assert_eq!(mission.timeline[0].state, "current");
        // The Round 1 fact went with the seed window (D-118).
        assert_eq!(mission.facts.len(), 6);
        assert!(
            mission
                .facts
                .iter()
                .any(|fact| fact.label == "Audio previews")
        );
        assert_eq!(
            mission.next_action.as_ref().unwrap().action_label,
            "Set up Round 1"
        );

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].actor, "Host");
        assert_eq!(entries[0].action, "Event created");
        assert_eq!(entries[0].subject, "Live Mission");

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// Add 500 host actions so the audit page has older pages.
    fn measured_event(db: &Db, rounds: u32) -> String {
        let event_id = synthetic_event(db, rounds);
        let now = now_secs();
        for index in 0..500 {
            AuditRepo::insert(
                db.conn(),
                &event_id,
                now + 10 + index,
                "Host",
                "Deadline kept",
                None,
                &serde_json::json!({ "note": format!("entry {index}") }).to_string(),
            )
            .unwrap();
        }
        event_id
    }

    fn measured_load<T>(
        db: &mut Db,
        counter: &std::sync::Arc<std::sync::atomic::AtomicUsize>,
        load: impl FnOnce(&Db) -> T,
    ) -> (T, std::time::Duration, usize) {
        counter.store(0, std::sync::atomic::Ordering::Relaxed);
        let started = std::time::Instant::now();
        let value = load(db);
        let elapsed = started.elapsed();
        (
            value,
            elapsed,
            counter.load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    /// MSW-261: measure the mission and audit loads on a synthetic
    /// 40-participant, 10-round event. Read the numbers with
    /// `cargo test -p monsquaz-swap msw261 -- --nocapture`.
    #[test]
    fn msw261_measure_the_mission_and_audit_loads() {
        let (mut db, directory) = test_db("msw261-measure");
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        db.trace_queries(counter.clone()).unwrap();
        let event_id = measured_event(&db, 10);
        let settings = SettingsDto::default();

        let (mission, mission_time, mission_queries) = measured_load(&mut db, &counter, |db| {
            mission_control(db, &settings).unwrap()
        });
        let (audit, audit_time, audit_queries) = measured_load(&mut db, &counter, |db| {
            audit_page(db, &settings, AUDIT_PAGE_SIZE, None).unwrap()
        });
        let before = audit.next_before_id;
        let (older, older_time, older_queries) = measured_load(&mut db, &counter, |db| {
            audit_page(db, &settings, AUDIT_PAGE_SIZE, before).unwrap()
        });
        let (last, _, _) = measured_load(&mut db, &counter, |db| {
            audit_page(db, &settings, AUDIT_PAGE_SIZE, older.next_before_id).unwrap()
        });
        eprintln!(
            "MSW-261 mission load: {mission_time:?}, {mission_queries} queries, {} rounds, {} activity rows",
            mission.rounds.len(),
            mission.activity.len()
        );
        eprintln!(
            "MSW-261 audit load: {audit_time:?}, {audit_queries} queries, {} of {} entries",
            audit.entries.len(),
            audit.total
        );
        eprintln!(
            "MSW-261 audit older page: {older_time:?}, {older_queries} queries, {} entries",
            older.entries.len()
        );
        assert_eq!(
            mission.rounds.len() as u32,
            mission.event.as_ref().unwrap().exchange_rounds + 1
        );
        assert_eq!(mission.activity.len(), 6);
        assert_eq!(audit.entries.len(), AUDIT_PAGE_SIZE);
        assert!(audit.has_more);
        assert_eq!(audit.total, 505);
        assert_eq!(older.entries.len(), AUDIT_PAGE_SIZE);
        assert!(older.has_more);
        assert_eq!(last.entries.len(), 105);
        assert!(!last.has_more);
        // The round loop must not reload the plan and the assignments for
        // every round: the query count stays below the 10-round baseline.
        // The fixed overhead grew by a few reads for activity names, the
        // pack name, and the round list. The guard still catches a per-round
        // reload, which would add many more.
        assert!(
            mission_queries < 150,
            "the mission load ran {mission_queries} queries"
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
        let _ = event_id;
    }

    /// MSW-261: the batched load returns exactly what one call per round
    /// returned. This is the equivalence guard for the round rows rewrite.
    #[test]
    fn unresolved_turns_for_rounds_matches_one_call_per_round() {
        let (db, directory) = test_db("msw261-turns");
        let event_id = synthetic_event(&db, 10);
        let indexes: Vec<u32> = (0..10).collect();
        let batched = swap_engine::unresolved_turns_for_rounds(&db, &event_id, &indexes).unwrap();
        for index in &indexes {
            assert_eq!(
                batched.get(index).cloned().unwrap_or_default(),
                swap_engine::unresolved_turns(&db, &event_id, *index).unwrap(),
                "round index {index}"
            );
        }
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// MSW-261: the round rows read the plan, the assignments, and the passed
    /// slots once, not once per round. The round states still follow the
    /// per-round definition.
    #[test]
    fn the_round_rows_load_scans_the_plan_once() {
        let (mut db, directory) = test_db("msw261-round-rows");
        let counter = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        db.trace_queries(counter.clone()).unwrap();
        let event_id = synthetic_event(&db, 10);
        let event = EventRepo::get(db.conn(), &event_id).unwrap().unwrap();
        let event_summary = summary(&db, &event).unwrap();
        counter.store(0, std::sync::atomic::Ordering::Relaxed);
        let rows = round_rows(&db, &event, &event_summary).unwrap();
        let queries = counter.load(std::sync::atomic::Ordering::Relaxed);
        eprintln!(
            "MSW-261 round_rows: {queries} queries for {} rounds",
            rows.len()
        );
        assert_eq!(rows.len() as u32, event_summary.exchange_rounds + 1);
        // Eleven per-round reloads cost about 55 queries; one pass costs 16.
        assert!(queries < 30, "round_rows ran {queries} queries");
        for (index, row) in rows.iter().skip(1).enumerate() {
            let turns = swap_engine::unresolved_turns(&db, &event_id, index as u32).unwrap();
            let opened = row.cells.iter().any(|cell| cell != "planned");
            let submitted = row
                .cells
                .iter()
                .all(|cell| cell == "submitted" || cell == "gap");
            let expected = if !opened {
                "planned"
            } else if turns.is_empty()
                && submitted
                && (row.round < event_summary.round
                    || matches!(event.state, EventState::Reveal | EventState::Archived))
            {
                "done"
            } else {
                "current"
            };
            assert_eq!(row.state, expected, "round {}", row.round);
        }
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_lock_action_counts_signups_without_seeds() {
        let (db, directory) = test_db("lock-counts");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Locked Soon".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..2 {
            let id = format!("u-seed-{index}");
            seed_person(&db, &created.id, &id, &format!("Seed {index}"));
            seed_track(&db, &created.id, &format!("T{index}"), &id);
        }
        for index in 0..2 {
            ParticipantRepo::upsert(
                db.conn(),
                &swap_db::ParticipantRecord {
                    event_id: created.id.clone(),
                    user_id: format!("u-signup-{index}"),
                    display_name: format!("Signup {index}"),
                    role: Role::Participant,
                    membership: Membership::SignedUp,
                    readiness: swap_core::Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 100,
                    updated_at: 100,
                },
            )
            .unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let event = mission.event.unwrap();
        assert_eq!(event.participants, 4);
        assert_eq!(event.seeded, 2);
        let action = mission.next_action.unwrap();
        // D-122: rounds mode closes Round 1 (and joining with it).
        assert_eq!(action.action_label, "Close Round 1");
        // R1 #6: one count with its total, no "invite another seed".
        assert!(
            action.detail.starts_with(
                "2 of 4 people sent their first track. The other 2 can still send one"
            ),
            "{}",
            action.detail
        );
        let seeds = mission
            .decisions
            .iter()
            .find(|decision| decision.kind == "Seeds")
            .unwrap();
        assert_eq!(seeds.title, "2 of 4 people sent their first track");
        assert!(!seeds.detail.contains("invite another seed"));
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: Rounds mode host copy never says close joining
    #[test]
    fn rounds_mode_host_copy_never_says_close_joining() {
        let (db, directory) = test_db("r4-close-round-1");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Round One".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "u-seed", "Seed");
        seed_track(&db, &created.id, "T0", "u-seed");
        seed_person(&db, &created.id, "u-dana", "Dana");
        swap_db::SeedRefusalRepo::record(
            db.conn(),
            &swap_db::SeedRefusalRecord {
                event_id: created.id.clone(),
                user_id: "u-dana".to_string(),
                track_code: String::new(),
                reason_code: "empty".to_string(),
                display_name: "Dana".to_string(),
                filename: "R1.it".to_string(),
                reason: "That file is empty.".to_string(),
                fix: "Ask for a new file.".to_string(),
                created_at: now_secs(),
            },
        )
        .unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let mut copy = serde_json::to_string(&mission).unwrap().to_lowercase();
        copy.push_str(&generate_host_plan(&db).unwrap_err().to_lowercase());
        copy.push_str(&lock_host_roster(&db).unwrap_err().to_lowercase());
        assert!(copy.contains("close round 1"), "{copy}");
        for banned in ["close joining", "joining closes"] {
            assert!(
                !copy.contains(banned),
                "rounds mode says {banned:?}: {copy}"
            );
        }
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_event_length_ignores_unseeded_signups() {
        let (db, directory) = test_db("event-length");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Length".to_string(),
                rounds: None,
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..3 {
            let id = format!("u-seed-{index}");
            seed_person(&db, &created.id, &id, &format!("Seed {index}"));
            seed_track(&db, &created.id, &format!("T{index}"), &id);
        }
        for index in 0..2 {
            ParticipantRepo::upsert(
                db.conn(),
                &swap_db::ParticipantRecord {
                    event_id: created.id.clone(),
                    user_id: format!("u-signup-{index}"),
                    display_name: format!("Signup {index}"),
                    role: Role::Participant,
                    membership: Membership::SignedUp,
                    readiness: swap_core::Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 100,
                    updated_at: 100,
                },
            )
            .unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let event = mission.event.unwrap();
        assert_eq!(event.seeded, 3);
        assert_eq!(event.exchange_rounds, 2);
        assert_eq!(event.total_rounds, 3);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_deadline_decision_names_the_holder_and_facts_hide_zero_fill_ins() {
        let (db, directory) = test_db("deadline-title");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Named Deadline".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        for (id, name, code) in [
            ("u-alice", "Alice", "A1"),
            ("u-bob", "Bob", "B1"),
            ("u-carol", "Carol", "C1"),
        ] {
            seed_person(&db, &current_event(&db).unwrap().unwrap().id, id, name);
            seed_track(&db, &current_event(&db).unwrap().unwrap().id, code, id);
        }
        lock_host_roster(&db).unwrap();
        generate_host_plan(&db).unwrap();
        start_host_event_with_channel(&db, None, false).unwrap();
        let event = current_event(&db).unwrap().unwrap();
        open_round(&db, &event.id, 0, now_secs()).unwrap();
        let assignment = AssignmentRepo::list_for_event(db.conn(), &event.id)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        swap_db::HostDecisionRepo::insert(
            db.conn(),
            &swap_db::HostDecisionRecord {
                id: "d-deadline".to_string(),
                event_id: event.id.clone(),
                assignment_id: Some(assignment.id.clone()),
                kind: "deadline".to_string(),
                status: "open".to_string(),
                requested_hours: None,
                created_at: now_secs(),
                decided_at: None,
                reason: None,
            },
        )
        .unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let name = ParticipantRepo::list_for_event(db.conn(), &event.id)
            .unwrap()
            .into_iter()
            .find(|person| person.user_id == assignment.participant_id)
            .unwrap()
            .display_name;
        let decision = mission
            .decisions
            .iter()
            .find(|decision| decision.kind == "Deadline")
            .unwrap();
        assert_eq!(
            decision.title,
            format!(
                "{name} missed the deadline for {}",
                track_label(&track_owners(&db, &event.id), &assignment.track_code)
            )
        );
        let people = mission
            .facts
            .iter()
            .find(|fact| fact.label == "People")
            .unwrap();
        assert_eq!(people.value, "3 active");

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // MSW-258: one host card per participant, track, and reason. The card
    // names the person and the fix, never the track code. A retry storm keeps
    // one card, and the card goes when the seed arrives.
    #[test]
    fn a_refused_seed_is_one_host_card_until_the_seed_arrives() {
        let (db, directory) = test_db("seed-refused-card");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Refusals".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "u-dana", "Dana");
        seed_person(&db, &created.id, "u-eli", "Eli");
        let record = swap_db::SeedRefusalRecord {
            event_id: created.id.clone(),
            user_id: "u-dana".to_string(),
            track_code: String::new(),
            reason_code: "too_large".to_string(),
            display_name: "Dana".to_string(),
            filename: "R15.it".to_string(),
            reason: "That file is 23.8 MB. This event takes up to 8 MB. Send a smaller file."
                .to_string(),
            fix: "Ask them for a smaller export, or raise the event's file limit.".to_string(),
            created_at: now_secs(),
        };
        assert!(
            swap_db::SeedRefusalRepo::record(db.conn(), &record).unwrap(),
            "the first refusal is a new card"
        );
        // A retry with the same reason is the same refusal.
        assert!(
            !swap_db::SeedRefusalRepo::record(db.conn(), &record).unwrap(),
            "a repeated refusal adds no card"
        );
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let cards: Vec<_> = mission
            .decisions
            .iter()
            .filter(|decision| decision.id.starts_with("seed-refused-"))
            .collect();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].title.contains("Dana"));
        assert!(cards[0].detail.contains("R15.it"));
        assert!(cards[0].detail.contains("23.8 MB"));
        assert!(cards[0].detail.contains("raise the event's file limit"));
        assert!(cards[0].track_code.is_none());
        assert!(!cards[0].detail.contains("Eli"));

        // A different reason is a different card.
        let mut empty = record.clone();
        empty.reason_code = "empty".to_string();
        empty.reason =
            "That file is empty. Export the track again and send the new file.".to_string();
        assert!(swap_db::SeedRefusalRepo::record(db.conn(), &empty).unwrap());
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert_eq!(
            mission
                .decisions
                .iter()
                .filter(|decision| decision.id.starts_with("seed-refused-"))
                .count(),
            2
        );

        // The seed arrived: every card for that person goes.
        swap_db::SeedRefusalRepo::resolve_for_user(db.conn(), &created.id, "u-dana", now_secs())
            .unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(
            mission
                .decisions
                .iter()
                .all(|decision| !decision.id.starts_with("seed-refused-")),
            "an accepted seed clears the refusal cards"
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_refusal_card_hides_the_track_code_of_a_replacement() {
        let (db, directory) = test_db("seed-refused-track");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Track Refusal".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "u-dana", "Dana");
        seed_track(&db, &created.id, "SD4NA", "u-dana");
        swap_db::SeedRefusalRepo::record(
            db.conn(),
            &swap_db::SeedRefusalRecord {
                event_id: created.id.clone(),
                user_id: "u-dana".to_string(),
                track_code: "SD4NA".to_string(),
                reason_code: "too_large".to_string(),
                display_name: "Dana".to_string(),
                filename: "R15.it".to_string(),
                reason: "Send a smaller file.".to_string(),
                fix: "Ask them for a smaller export.".to_string(),
                created_at: now_secs(),
            },
        )
        .unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let card = mission
            .decisions
            .iter()
            .find(|decision| decision.id.starts_with("seed-refused-"))
            .unwrap();
        assert!(card.track_code.is_none());
        assert!(!card.detail.contains("SD4NA"));
        assert!(!card.title.contains("SD4NA"));

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_414_day_old_fill_in_card_is_not_the_next_call() {
        let (db, directory) = test_db("stale-fill-in");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Stale Card".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let now = now_secs();
        swap_db::HostDecisionRepo::insert(
            db.conn(),
            &swap_db::HostDecisionRecord {
                id: "d-stale-fill-in".to_string(),
                event_id: created.id.clone(),
                assignment_id: None,
                kind: "fill_in".to_string(),
                status: "open".to_string(),
                requested_hours: None,
                created_at: now - 414 * 86_400,
                decided_at: None,
                reason: None,
            },
        )
        .unwrap();
        // A restored backup can hold this card after the event revealed.
        EventRepo::set_state(db.conn(), &created.id, EventState::Reveal, now).unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(
            mission.decisions.iter().all(|card| card.kind != "Fill-in"),
            "a card from an earlier phase must not be the next call"
        );
        assert!(mission.next_action.is_none());

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// MSW-285: the mission DTO, the roster rows, the status post, and the
    /// handover sheet read one count for the same event.
    #[test]
    fn the_missions_numbers_agree_across_surfaces() {
        let directory = tempfile::tempdir().unwrap();
        let store = swap_files::BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        let settings = EventSettings {
            mode: Mode::Queue,
            queue_claims_per_participant: Some(2),
            ..EventSettings::default()
        };
        swap_engine::create_event_with_secret(
            &db,
            "evt-numbers",
            "Numbers",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        MetaRepo::set(db.conn(), "host.current_event", "evt-numbers").unwrap();
        open_seed_round(&db, "evt-numbers", 100_000, None, 1_000).unwrap();
        for index in 0..4u8 {
            let mut bytes = b"IMPM".to_vec();
            bytes.resize(64, index);
            swap_engine::join_with_seed(
                &db,
                &store,
                &swap_engine::PassthroughPreparer,
                &swap_engine::JoinRequest {
                    event_id: "evt-numbers",
                    user_id: &format!("user-{index}"),
                    display_name: &format!("Person {index}"),
                    timezone: "Europe/Stockholm",
                    max_handoffs: 20,
                    filename: "seed.it",
                    bytes: &bytes,
                },
                1_000,
            )
            .unwrap();
        }
        lock_roster(&db, "evt-numbers", 1_100).unwrap();
        start_queue_event(&db, "evt-numbers", 1_200).unwrap();
        dispatch_queue_wave(&db, "evt-numbers", 1_300).unwrap();

        let event = current_event(&db).unwrap().unwrap();
        let summary = summary(&db, &event).unwrap();
        let people = people_data(&db).unwrap();
        let coverage = queue_coverage(&db, "evt-numbers").unwrap();
        let text = swap_engine::status_post::status_post_text(&db, "evt-numbers", 1_300)
            .unwrap()
            .unwrap();
        let sheet = handover_sheet(&db, "evt-numbers", 1_300).unwrap();

        // Mission and People count the same people.
        assert_eq!(summary.participants, coverage.participants);
        assert_eq!(people.rows.len(), coverage.participants);
        // The event states one claim cap, and the claim target multiplies it.
        assert_eq!(summary.claim_cap, 2);
        assert_eq!(
            coverage.target_handoffs,
            summary.claim_cap * coverage.participants
        );
        // Waiting is the claims still reachable, never the whole pair space.
        assert_eq!(
            coverage.waiting_claims,
            coverage.target_handoffs - coverage.exposed_pairs - coverage.offered_pairs
        );
        // The status post Ready count is the roster rule: no track held.
        let ready = people
            .rows
            .iter()
            .filter(|row| {
                row.status == "Ready" && !row.late && row.holding.is_none() && row.expiry_count == 0
            })
            .count();
        if let Some(shown) = text
            .split("Ready ")
            .nth(1)
            .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|value| value.parse::<usize>().ok())
        {
            assert_eq!(shown, ready, "{text}");
        }
        // The round total is one number for the handover sheet and the DTO.
        assert_eq!(sheet.header.rounds, summary.total_rounds);
        assert_eq!(sheet.header.tracks, summary.tracks);
    }
}
