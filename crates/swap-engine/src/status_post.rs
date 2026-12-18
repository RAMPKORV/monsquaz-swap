//! The living status post (MSW-196).
//!
//! The bot keeps exactly one message in the announcement channel. It creates
//! the message on first need, then edits that same message in place. The
//! message id lives in the database, so a restart edits the same message.
//! Edits are coalesced, the post never names a person or a track, and a
//! Discord failure is recorded once and retried at most once.
//!
//! The post shows only aggregate facts: the event name, the phase, the round,
//! the counts, and the next deadline. It does not show the seed owner, a
//! track title, a participant name, a track code, or the assignment matrix.

use swap_core::{EventState, RoundStatus};
use swap_db::{
    AssignmentRepo, AuditRepo, Connection, Db, DbError, EventRepo, MetaRepo, ParticipantRepo,
    PlanRepo, RoundRepo, TrackRepo,
};

use crate::delivery::{PendingDelivery, enqueue_pending};
use crate::engine::{EngineError, load_event, parse_settings};
use crate::settings::Mode;

/// One edit per this many seconds when several changes land together.
pub const STATUS_POST_DEBOUNCE_SECS: i64 = 5;

/// The result of one refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusPostOutcome {
    /// The setting is off, or no channel is known.
    Disabled,
    /// The post already says this.
    Unchanged,
    /// The new text waits for the debounce window.
    Deferred,
    /// A create or edit row is in the outbox.
    Queued,
}

fn key(event_id: &str, name: &str) -> String {
    format!("status_post.{name}.{event_id}")
}

/// The channel of the post. The announcement channel records it when the seed
/// round opens or the event starts. The reveal channel is the fallback.
pub(crate) fn stored_channel(conn: &Connection, event_id: &str) -> Result<Option<String>, DbError> {
    let channel = MetaRepo::get(conn, &key(event_id, "channel"))?;
    Ok(channel.filter(|value| !value.trim().is_empty()))
}

/// The message id of the post, when the bot created it.
pub(crate) fn message_id(conn: &Connection, event_id: &str) -> Result<Option<String>, DbError> {
    let message = MetaRepo::get(conn, &key(event_id, "message"))?;
    Ok(message.filter(|value| !value.trim().is_empty()))
}

pub(crate) fn set_message_id(
    conn: &Connection,
    event_id: &str,
    message_id: &str,
) -> Result<(), DbError> {
    MetaRepo::set(conn, &key(event_id, "message"), message_id)
}

pub(crate) fn record_sent(conn: &Connection, event_id: &str, content: &str) -> Result<(), DbError> {
    MetaRepo::set(conn, &key(event_id, "sent"), content)
}

/// Record the reveal channel, so the closing note points at the reveal.
pub fn record_reveal_channel(
    conn: &Connection,
    event_id: &str,
    channel_id: &str,
) -> Result<(), DbError> {
    MetaRepo::set(conn, &key(event_id, "reveal"), channel_id)
}

/// Record the message id and the text that Discord accepted. A recreate gets
/// one audit entry and one host notice, whatever the cause.
pub(crate) fn record_posted(
    conn: &Connection,
    event_id: &str,
    message_id: &str,
    content: &str,
    recreated: bool,
    now: i64,
) -> Result<(), EngineError> {
    set_message_id(conn, event_id, message_id)?;
    record_sent(conn, event_id, content)?;
    if recreated {
        record_issue(
            conn,
            event_id,
            "deleted",
            "Status post recreated",
            &issue_notice("deleted", ""),
            now,
        )?;
    }
    Ok(())
}

fn flag(conn: &Connection, event_id: &str, name: &str) -> Result<bool, DbError> {
    Ok(MetaRepo::get(conn, &key(event_id, name))?.is_some_and(|value| value == "1"))
}

fn set_flag(conn: &Connection, event_id: &str, name: &str) -> Result<(), DbError> {
    MetaRepo::set(conn, &key(event_id, name), "1")
}

/// Record one failure that the host must see. The first call writes the audit
/// entry and the host notice. Later calls do nothing, so a broken permission
/// does not flood the host channel.
pub(crate) fn record_issue(
    conn: &Connection,
    event_id: &str,
    name: &str,
    action: &str,
    content: &str,
    now: i64,
) -> Result<(), EngineError> {
    let flag_name = format!("issue.{name}");
    if flag(conn, event_id, &flag_name)? {
        return Ok(());
    }
    set_flag(conn, event_id, &flag_name)?;
    AuditRepo::insert(
        conn,
        event_id,
        now,
        "worker",
        action,
        None,
        &serde_json::json!({ "statusPost": name }).to_string(),
    )?;
    enqueue_pending(
        conn,
        event_id,
        &PendingDelivery::HostAlert {
            key: format!("notice:status_post:{name}"),
            content: content.to_string(),
        },
        now,
    )?;
    Ok(())
}

/// The host notice for a known status post problem.
pub(crate) fn issue_notice(name: &str, error: &str) -> String {
    match name {
        "deleted" => {
            "The status post was deleted. The bot made one new post and recorded it.".to_string()
        }
        "pin" => format!(
            "The bot could not pin the status post. Give the bot Manage Messages in the announcement channel. {error}"
        ),
        "failed" => format!(
            "The status post could not be updated after one retry. Check the bot permission in the announcement channel. {error}"
        ),
        _ => format!("The status post has a problem. {error}"),
    }
}

/// Render the current status post. `None` means that the post has no useful
/// facts yet, such as an event with no name.
pub fn status_post_text(db: &Db, event_id: &str, now: i64) -> Result<Option<String>, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    if !settings.status_post {
        return Ok(None);
    }
    render(db.conn(), &event, &settings, now)
}

fn render(
    conn: &Connection,
    event: &swap_db::EventRecord,
    settings: &crate::settings::EventSettings,
    now: i64,
) -> Result<Option<String>, EngineError> {
    if event.name.trim().is_empty() {
        return Ok(None);
    }
    let name = event.name.trim();
    let rounds = RoundRepo::list_for_event(conn, &event.id)?;
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        let reveal = MetaRepo::get(conn, &key(&event.id, "reveal"))?
            .filter(|channel| !channel.trim().is_empty())
            .or(stored_channel(conn, &event.id)?);
        let where_to = reveal
            .map(|channel| format!(" The reveal is in <#{channel}>."))
            .unwrap_or_else(|| " The reveal is here.".to_string());
        return Ok(Some(format!(
            "**{name}**\nThe event is complete.{where_to}"
        )));
    }
    let participants = ParticipantRepo::list_for_event(conn, &event.id)?;
    let joined = crate::counts::joined(&participants);
    // MSW-285: Ready means no track held now, the same rule the roster shows.
    let active = AssignmentRepo::list_active(conn, &event.id)?;
    let holders = crate::counts::holding_ids(&active);
    let late: std::collections::HashSet<&str> = active
        .iter()
        .filter(|assignment| assignment.status == swap_core::AssignmentStatus::Overdue)
        .map(|assignment| assignment.participant_id.as_str())
        .collect();
    let counts = crate::counts::roster_counts(&participants, &holders, &late);
    let ready = counts.ready;
    let seeds = TrackRepo::list_for_event(conn, &event.id)?.len();
    let plan = PlanRepo::latest(conn, &event.id)?;
    let total = (settings.mode == Mode::Classic)
        .then(|| {
            crate::counts::total_rounds(
                plan.map(|plan| plan.rounds),
                !rounds.is_empty(),
                seeds,
                settings.rounds,
            )
        })
        .filter(|rounds| *rounds > 0);

    let open = rounds
        .iter()
        .find(|round| round.status == RoundStatus::Open);
    let queue_phase = if settings.mode == Mode::Queue
        && matches!(event.state, EventState::Active | EventState::Paused)
    {
        Some(crate::engine::queue_phase_in(
            conn,
            &event.id,
            event.state,
            now,
        )?)
    } else {
        None
    };
    let exchanges_closed = !rounds.is_empty()
        && rounds
            .iter()
            .filter(|round| round.kind == swap_core::RoundKind::Exchange)
            .all(|round| matches!(round.status, RoundStatus::Closed | RoundStatus::Cancelled));
    let next_planned = rounds
        .iter()
        .filter(|round| round.status == RoundStatus::Planned)
        .min_by_key(|round| round.round_no);
    // A paused signup is still the signup: it takes joiners and seeds.
    let paused_signup = event.state == EventState::Paused
        && crate::engine::paused_signup_in(conn, &event.id, event.state).unwrap_or(false);
    let phase_state = if paused_signup {
        EventState::Signup
    } else {
        event.state
    };
    let phase = match phase_state {
        EventState::Draft => "Setup".to_string(),
        // D-116: Round 1 is a normal round; the queue has no rounds.
        EventState::Signup if settings.mode == Mode::Queue => "Joining".to_string(),
        EventState::Signup => format!("{} · joining open", round_label("Round", 1, total)),
        EventState::ScheduleReview if settings.mode == Mode::Queue => {
            "Joining is closed".to_string()
        }
        EventState::ScheduleReview => "Schedule review".to_string(),
        EventState::Paused if settings.mode == Mode::Queue => match queue_phase {
            Some(crate::engine::QueuePhase::Stopped) => "Queue stopped".to_string(),
            _ => "Paused".to_string(),
        },
        EventState::Paused => match open {
            Some(round) => format!("Paused · {}", round_label("Round", round.round_no, total)),
            None => "Paused".to_string(),
        },
        EventState::Active if settings.mode == Mode::Queue => match queue_phase {
            Some(crate::engine::QueuePhase::Stopped) => "Queue stopped".to_string(),
            Some(crate::engine::QueuePhase::Done) => "Queue finished".to_string(),
            _ => "Queue running".to_string(),
        },
        EventState::Active => match open {
            Some(round) => round_label("Round", round.round_no, total),
            None if exchanges_closed => "All rounds are in".to_string(),
            None => match next_planned {
                Some(round) => format!(
                    "Between rounds · next is {}",
                    round_label("round", round.round_no, total).to_lowercase()
                ),
                None => "Between rounds".to_string(),
            },
        },
        EventState::Reveal | EventState::Archived => unreachable!("handled above"),
    };

    // D-126: the post judges and names the deadline on the pause clock.
    let clock = crate::engine::deadline_clock(conn, &event.id, now)?;
    let shift = (now - clock).max(0);
    let deadline = open.and_then(|round| round.deadline_at).or_else(|| {
        rounds
            .iter()
            .filter(|round| matches!(round.status, RoundStatus::Planned | RoundStatus::Open))
            .filter_map(|round| round.deadline_at)
            .filter(|deadline| *deadline >= clock)
            .min()
    });
    let deadline_line = deadline.map_or_else(
        || "No deadline yet.".to_string(),
        |deadline| {
            if deadline <= clock {
                "The deadline passed.".to_string()
            } else if event.state == EventState::Paused {
                // A relative stamp keeps counting while the pause is frozen.
                format!(
                    "Next deadline <t:{}:f>, on hold until the host resumes.",
                    deadline + shift
                )
            } else {
                format!("Next deadline <t:{}:R>.", deadline + shift)
            }
        },
    );

    // During signup the post owns the one join step. "Ready" is a roster
    // answer for later phases, so it does not appear before the seeds are in.
    // S9: after the roster lock the seed ratio reads as missing seeds; the
    // post counts the tracks instead.
    let roster = if paused_signup || matches!(event.state, EventState::Signup) {
        format!("Joined {joined} · Tracks in {seeds}\nType `/swap join` here to join.")
    } else {
        format!("Joined {joined} · Tracks: {seeds} · Ready {ready}")
    };
    // S9: the post says what the event is first (D-114 for the open schedule).
    let open_schedule = settings.schedule_visibility.as_deref() == Some("Open");
    let about = crate::copy::about_line(open_schedule);
    let footer = if open_schedule {
        "This post lists no names. The open schedule shows who edits each track."
    } else {
        "Names stay out of this post until the reveal."
    };
    Ok(Some(format!(
        "**{name}**\n{about}\n{phase}\n{roster}\n{deadline_line}\n{footer}"
    )))
}

fn round_label(noun: &str, round: u32, total: Option<u32>) -> String {
    match total {
        Some(total) => format!("{noun} {round} of {total}"),
        None => format!("{noun} {round}"),
    }
}

/// Bring the status post up to date. The caller passes the channel when it
/// knows it. The seed round and the event start store it for later calls.
pub fn refresh_status_post(
    db: &Db,
    event_id: &str,
    channel_id: Option<&str>,
    now: i64,
) -> Result<StatusPostOutcome, EngineError> {
    if let Some(channel_id) = channel_id.filter(|channel| !channel.trim().is_empty()) {
        MetaRepo::set(db.conn(), &key(event_id, "channel"), channel_id.trim())?;
    }
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    if !settings.status_post {
        return Ok(StatusPostOutcome::Disabled);
    }
    let Some(channel) = stored_channel(db.conn(), event_id)? else {
        return Ok(StatusPostOutcome::Disabled);
    };
    let Some(text) = render(db.conn(), &event, &settings, now)? else {
        return Ok(StatusPostOutcome::Disabled);
    };
    let sent = MetaRepo::get(db.conn(), &key(event_id, "sent"))?;
    if sent.as_deref() == Some(text.as_str()) {
        // Nothing new. Drop a stale pending text from an earlier burst.
        MetaRepo::set(db.conn(), &key(event_id, "pending"), "")?;
        return Ok(StatusPostOutcome::Unchanged);
    }
    let stored_message = message_id(db.conn(), event_id)?;
    let next_edit = |text: String| -> Result<StatusPostOutcome, EngineError> {
        enqueue_pending(
            db.conn(),
            event_id,
            &PendingDelivery::StatusPost {
                event_id: event_id.to_string(),
                channel_id: channel.clone(),
                content: text,
            },
            now,
        )?;
        MetaRepo::set(
            db.conn(),
            &key(event_id, "next_edit_at"),
            &(now + STATUS_POST_DEBOUNCE_SECS).to_string(),
        )?;
        MetaRepo::set(db.conn(), &key(event_id, "pending"), "")?;
        Ok(StatusPostOutcome::Queued)
    };
    // The first post appears at once. Later edits trail the debounce window,
    // so a burst of state changes makes one edit with the latest facts.
    if stored_message.is_none() {
        return next_edit(text);
    }
    let pending =
        MetaRepo::get(db.conn(), &key(event_id, "pending"))?.filter(|value| !value.is_empty());
    let due = MetaRepo::get(db.conn(), &key(event_id, "next_edit_at"))?
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    if pending.is_none() {
        // Start the window. This change is not an edit yet.
        MetaRepo::set(db.conn(), &key(event_id, "pending"), &text)?;
        MetaRepo::set(
            db.conn(),
            &key(event_id, "next_edit_at"),
            &(now + STATUS_POST_DEBOUNCE_SECS).to_string(),
        )?;
        return Ok(StatusPostOutcome::Deferred);
    }
    MetaRepo::set(db.conn(), &key(event_id, "pending"), &text)?;
    if now < due {
        return Ok(StatusPostOutcome::Deferred);
    }
    next_edit(text)
}

/// Apply a pending text once its debounce window ends, without a new state
/// change. The dispatch loop calls this so a burst still lands.
pub fn flush_status_post(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<StatusPostOutcome, EngineError> {
    refresh_status_post(db, event_id, None, now)
}

/// Flush every event that can hold a post. The current event comes from the
/// host mark, and active events are read from the event table.
pub fn flush_current_status_post(db: &Db, now: i64) -> Result<(), EngineError> {
    let mut events: Vec<String> = Vec::new();
    if let Some(current) = MetaRepo::get(db.conn(), "host.current_event")?
        && !current.is_empty()
    {
        events.push(current);
    }
    for event in EventRepo::list_active(db.conn())? {
        if !events.contains(&event.id) {
            events.push(event.id);
        }
    }
    for event_id in events {
        flush_status_post(db, &event_id, now)?;
    }
    Ok(())
}

/// Refresh without failing the state change that the caller just committed.
/// The post is a courtesy, not part of the event rules.
pub fn refresh_quietly(db: &Db, event_id: &str, channel_id: Option<&str>, now: i64) {
    if let Err(error) = refresh_status_post(db, event_id, channel_id, now) {
        eprintln!("status post refresh failed: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delivery::dispatch_pending;
    use crate::engine::{
        JoinRequest, create_event, generate_schedule, join_with_seed, lock_roster, open_seed_round,
        signup, start_event_with_channel,
    };
    use crate::prepare::PassthroughPreparer;
    use crate::settings::EventSettings;
    use swap_db::AuditRepo;
    use swap_discord::{DiscordChannelId, FakeDiscord, MessageId};
    use swap_files::BlobStore;
    use tempfile::TempDir;

    const EVENT: &str = "evt-status";
    const CHANNEL: &str = "chan-announce";
    const REVEAL: &str = "chan-reveal";
    const T0: i64 = 10_000;
    const T1: i64 = 11_000;
    const T2: i64 = 12_000;

    struct Fixture {
        db: Db,
        store: BlobStore,
        _directory: TempDir,
    }

    fn fixture(settings: EventSettings) -> Fixture {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        create_event(&db, EVENT, "Test Swap", 42, &settings, T0).unwrap();
        MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
        Fixture {
            db,
            store,
            _directory: directory,
        }
    }

    fn default_settings() -> EventSettings {
        EventSettings {
            rounds: Some(3),
            ..EventSettings::default()
        }
    }

    fn open_round_one(fixture: &Fixture, now: i64) {
        open_seed_round(&fixture.db, EVENT, T2 + 200_000, Some(CHANNEL), now).unwrap();
    }

    fn join(fixture: &Fixture, index: usize, now: i64) -> String {
        let user = format!("user-{index}");
        let outcome = join_with_seed(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user,
                display_name: &format!("Person {index}"),
                timezone: "Europe/Stockholm",
                max_handoffs: 2,
                filename: "seed.it",
                bytes: b"IMPMstatus-seed",
            },
            now,
        )
        .unwrap();
        outcome.track_code
    }

    fn status_rows(conn: &Connection) -> Vec<swap_db::DeliveryRecord> {
        swap_db::DeliveryRepo::pending(conn, 100)
            .unwrap()
            .into_iter()
            .filter(|row| row.kind == "status_post")
            .collect()
    }

    #[test]
    fn every_seed_phase_renders_the_right_facts() {
        let fixture = fixture(default_settings());
        open_round_one(&fixture, T0);
        signup(&fixture.db, EVENT, "user-a", "Ada", "UTC", 2, T1).unwrap();
        signup(&fixture.db, EVENT, "user-b", "Bo", "UTC", 2, T1).unwrap();
        join(&fixture, 1, T1);

        let text = status_post_text(&fixture.db, EVENT, T1).unwrap().unwrap();
        assert!(text.contains("**Test Swap**"), "{text}");
        // One seed allows no exchange round, so Round 1 is the length.
        assert!(text.contains("Round 1 of 1 · joining open"), "{text}");
        assert!(text.contains("Joined 3"), "{text}");
        assert!(text.contains("Tracks in 1"), "{text}");
        // During signup the post carries the one join step, not a roster
        // readiness total that nobody can act on yet.
        assert!(text.contains("Type `/swap join` here to join."), "{text}");
        assert!(!text.contains("Ready 3"), "{text}");
        assert!(text.contains("<t:"), "{text}");
        assert!(text.contains("<t:212000:R>"), "{text}");
        assert!(
            text.contains("Names stay out of this post until the reveal."),
            "{text}"
        );
    }

    #[test]
    fn the_status_post_never_names_a_person_a_title_or_a_code() {
        let fixture = fixture(EventSettings {
            rounds: Some(1),
            ..default_settings()
        });
        open_round_one(&fixture, T0);
        join(&fixture, 1, T1);
        let code = join(&fixture, 2, T1);
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        generate_schedule(&fixture.db, EVENT, T1).unwrap();
        start_event_with_channel(&fixture.db, EVENT, Some(CHANNEL), T2).unwrap();
        swap_db::TrackTitleRepo::upsert(
            fixture.db.conn(),
            &swap_db::TrackTitleRecord {
                event_id: EVENT.to_string(),
                track_code: code.clone(),
                title: "Midnight Garden".to_string(),
                set_by: "user-2".to_string(),
                created_at: T2,
            },
        )
        .unwrap();

        let text = status_post_text(&fixture.db, EVENT, T2).unwrap().unwrap();
        for secret in [
            "Person 1",
            "Person 2",
            "user-1",
            "user-2",
            "Midnight Garden",
            code.as_str(),
        ] {
            assert!(!text.contains(secret), "the post leaked {secret}: {text}");
        }
    }

    // scenario: Public progress does not expose a person
    #[test]
    fn the_progress_post_names_no_late_person_and_counts_only_totals() {
        let fixture = fixture(EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        });
        open_round_one(&fixture, T0);
        for index in 1..=3 {
            join(&fixture, index, T1);
        }
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        generate_schedule(&fixture.db, EVENT, T1).unwrap();
        start_event_with_channel(&fixture.db, EVENT, Some(CHANNEL), T2).unwrap();
        crate::engine::open_round(&fixture.db, EVENT, 0, T2).unwrap();
        let late = AssignmentRepo::list_active(fixture.db.conn(), EVENT).unwrap()[0].clone();
        crate::engine::claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &late.id,
            &late.participant_id,
            T2 + 1,
        )
        .unwrap();
        AssignmentRepo::update_status(
            fixture.db.conn(),
            &late.id,
            swap_core::AssignmentStatus::Overdue,
            T2 + 2,
        )
        .unwrap();

        let text = status_post_text(&fixture.db, EVENT, T2 + 3)
            .unwrap()
            .unwrap();
        assert!(text.contains("Round 2 of"), "the round state: {text}");
        assert!(
            text.contains("Next deadline <t:"),
            "the next deadline: {text}"
        );
        assert!(
            text.contains("Joined 3 · Tracks: 3 · Ready 2"),
            "totals only: {text}"
        );
        let late_name = ParticipantRepo::get(fixture.db.conn(), EVENT, &late.participant_id)
            .unwrap()
            .unwrap()
            .display_name;
        for secret in [
            late_name.as_str(),
            late.participant_id.as_str(),
            "Person",
            "late",
        ] {
            assert!(!text.contains(secret), "the post leaked {secret}: {text}");
        }
    }

    #[tokio::test]
    async fn a_burst_of_ten_joins_edits_the_post_once() {
        let fixture = fixture(default_settings());
        open_round_one(&fixture, T0);
        let discord = FakeDiscord::new();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T0, 100)
            .await
            .unwrap();
        for index in 0..10 {
            join(&fixture, index, T1);
        }
        // No edit leaves inside the window. Every join updates the same
        // waiting text.
        assert!(
            status_rows(fixture.db.conn()).is_empty(),
            "no edit before the window ends"
        );
        flush_status_post(&fixture.db, EVENT, T1 + STATUS_POST_DEBOUNCE_SECS).unwrap();
        assert_eq!(
            status_rows(fixture.db.conn()).len(),
            1,
            "one edit after the window"
        );

        dispatch_pending(
            &fixture.db,
            &fixture.store,
            &discord,
            T1 + STATUS_POST_DEBOUNCE_SECS,
            100,
        )
        .await
        .unwrap();
        let edits: Vec<_> = discord
            .edits()
            .into_iter()
            .filter(|edit| edit.message.content.contains("Test Swap"))
            .collect();
        assert_eq!(edits.len(), 1, "ten joins make one edit");
        assert!(edits[0].message.content.contains("Joined 10"));
    }

    #[tokio::test]
    async fn a_restart_edits_the_same_message() {
        let fixture = fixture(default_settings());
        open_round_one(&fixture, T0);
        let discord = FakeDiscord::new();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T0, 100)
            .await
            .unwrap();
        let created = message_id(fixture.db.conn(), EVENT).unwrap().unwrap();
        let messages = discord.channel_messages().len();

        join(&fixture, 0, T1);
        flush_status_post(&fixture.db, EVENT, T1 + 5).unwrap();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T1 + 5, 100)
            .await
            .unwrap();
        join(&fixture, 1, T1 + 10);
        flush_status_post(&fixture.db, EVENT, T1 + 15).unwrap();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T1 + 15, 100)
            .await
            .unwrap();

        assert_eq!(
            message_id(fixture.db.conn(), EVENT).unwrap().unwrap(),
            created
        );
        assert_eq!(discord.channel_messages().len(), messages, "no second post");
        assert!(
            discord
                .edits()
                .iter()
                .any(|edit| edit.message_id == MessageId::new(created.clone()))
        );
    }

    #[tokio::test]
    async fn a_deleted_post_is_recreated_once_and_recorded() {
        let fixture = fixture(default_settings());
        open_round_one(&fixture, T0);
        let discord = FakeDiscord::new();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T0, 100)
            .await
            .unwrap();
        let first = message_id(fixture.db.conn(), EVENT).unwrap().unwrap();
        discord.delete_channel_message(
            &DiscordChannelId::new(CHANNEL),
            &MessageId::new(first.clone()),
        );

        join(&fixture, 0, T1);
        flush_status_post(&fixture.db, EVENT, T1 + 5).unwrap();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T1 + 5, 100)
            .await
            .unwrap();

        let second = message_id(fixture.db.conn(), EVENT).unwrap().unwrap();
        assert_ne!(second, first, "the bot made one new post");
        let audits = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
        assert_eq!(
            audits
                .iter()
                .filter(|entry| entry.action == "Status post recreated")
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn a_permission_failure_alerts_once_and_retries_once() {
        let fixture = fixture(default_settings());
        open_round_one(&fixture, T0);
        let discord = FakeDiscord::new();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T0, 100)
            .await
            .unwrap();
        discord.fail_next_edit(swap_discord::DiscordError::MissingAccess);

        join(&fixture, 0, T1);
        flush_status_post(&fixture.db, EVENT, T1 + 5).unwrap();
        let first = dispatch_pending(&fixture.db, &fixture.store, &discord, T1 + 5, 100)
            .await
            .unwrap();
        assert_eq!(first.retried, 1);
        discord.fail_next_edit(swap_discord::DiscordError::MissingAccess);
        let second = dispatch_pending(&fixture.db, &fixture.store, &discord, T1 + 40, 100)
            .await
            .unwrap();
        assert_eq!(second.failed, 1);

        let audits = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
        assert_eq!(
            audits
                .iter()
                .filter(|entry| entry.action == "Status post failed")
                .count(),
            1
        );
        assert_eq!(status_rows(fixture.db.conn()).len(), 0, "the retry stops");
        assert!(
            discord
                .edits()
                .iter()
                .all(|edit| !edit.message.content.contains("Joined 2"))
        );
    }

    #[tokio::test]
    async fn a_pin_failure_is_recorded_once() {
        let fixture = fixture(default_settings());
        open_round_one(&fixture, T0);
        let discord = FakeDiscord::new();
        discord.fail_next_pin(swap_discord::DiscordError::MissingAccess);
        dispatch_pending(&fixture.db, &fixture.store, &discord, T0, 100)
            .await
            .unwrap();

        let audits = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
        assert_eq!(
            audits
                .iter()
                .filter(|entry| entry.action == "Status post pin failed")
                .count(),
            1
        );

        join(&fixture, 0, T1);
        flush_status_post(&fixture.db, EVENT, T1 + 5).unwrap();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T1 + 5, 100)
            .await
            .unwrap();
        let audits = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
        assert_eq!(
            audits
                .iter()
                .filter(|entry| entry.action == "Status post pin failed")
                .count(),
            1,
            "a second failure is not recorded again"
        );
    }

    #[tokio::test]
    async fn the_post_is_pinned_after_it_is_created() {
        let fixture = fixture(default_settings());
        open_round_one(&fixture, T0);
        let discord = FakeDiscord::new();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T0, 100)
            .await
            .unwrap();
        assert_eq!(discord.pins().len(), 1);
        assert_eq!(discord.pins()[0].0, DiscordChannelId::new(CHANNEL));
    }

    #[tokio::test]
    async fn the_toggle_off_sends_no_status_post() {
        let fixture = fixture(EventSettings {
            status_post: false,
            ..default_settings()
        });
        open_round_one(&fixture, T0);
        join(&fixture, 0, T1);
        let discord = FakeDiscord::new();
        dispatch_pending(&fixture.db, &fixture.store, &discord, T1, 100)
            .await
            .unwrap();
        assert!(status_rows(fixture.db.conn()).is_empty());
        assert!(
            discord
                .channel_messages()
                .iter()
                .all(|message| !message.message.content.contains("Test Swap"))
        );
    }

    #[test]
    fn the_reveal_turns_the_post_into_a_closing_note() {
        let fixture = fixture(default_settings());
        open_round_one(&fixture, T0);
        join(&fixture, 0, T1);
        record_reveal_channel(fixture.db.conn(), EVENT, REVEAL).unwrap();
        swap_db::EventRepo::set_state(fixture.db.conn(), EVENT, swap_core::EventState::Reveal, T2)
            .unwrap();
        refresh_status_post(&fixture.db, EVENT, None, T2).unwrap();
        let rows = status_rows(fixture.db.conn());
        let payload = PendingDelivery::decode(&rows.last().unwrap().payload).unwrap();
        let PendingDelivery::StatusPost { content, .. } = payload else {
            panic!("not a status post");
        };
        assert!(content.contains("The event is complete."), "{content}");
        assert!(content.contains(&format!("<#{REVEAL}>")), "{content}");
        assert!(!content.contains("Joined"), "{content}");
    }

    #[tokio::test]
    async fn a_post_with_no_channel_waits() {
        let fixture = fixture(default_settings());
        let outcome = refresh_status_post(&fixture.db, EVENT, None, T1).unwrap();
        assert_eq!(outcome, StatusPostOutcome::Disabled);
        assert!(status_rows(fixture.db.conn()).is_empty());
    }
}
