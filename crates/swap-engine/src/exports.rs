//! The two document exports: the host runbook and the personal keepsakes.
//!
//! Both read the same event data as the handover sheet and the reveal package.
//! They write one ZIP each through [`zip_bytes`], which uses the same Deflated
//! entries as the reveal package.
//!
//! The runbook is a host document. It holds no participant name, no seed
//! owner, and no track title before the reveal, so the host can open it on a
//! shared screen. The keepsake holds one person's own turns and their final
//! audio. It credits other people only after the reveal, in the same words as
//! the reveal package.

use std::collections::HashMap;
use std::io::Write as _;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use swap_core::{AssignmentStatus, EventState, Membership, RoundKind, RoundStatus};
use swap_db::{
    AssignmentRecord, AssignmentRepo, Db, EventRepo, FileRecord, FileRepo, HiddenCreditRepo,
    ParticipantRepo, PlanRepo, RoundRepo, TrackRepo,
};
use swap_files::BlobStore;

use crate::engine::{EngineError, load_event, parse_settings};
use crate::settings::{EventSettings, Mode};

/// One file in an export ZIP.
pub struct ZipEntry {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The shared ZIP writer. The reveal package uses the same Deflated entries.
pub fn zip_bytes(entries: Vec<ZipEntry>) -> Result<Vec<u8>, ExportError> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for entry in entries {
        writer
            .start_file(&entry.name, options)
            .map_err(|error| ExportError::Zip(error.to_string()))?;
        writer
            .write_all(&entry.bytes)
            .map_err(|error| ExportError::Zip(error.to_string()))?;
    }
    writer
        .finish()
        .map(|cursor| cursor.into_inner())
        .map_err(|error| ExportError::Zip(error.to_string()))
}

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Db(#[from] swap_db::DbError),
    #[error(transparent)]
    Store(#[from] swap_files::StoreError),
    #[error("the keepsake export needs a final file for {tracks}; nothing was written")]
    MissingFinalAudio { tracks: String },
    #[error("the keepsake export needs a file for {track} on {turn}; nothing was written")]
    MissingOwnFile { track: String, turn: String },
    #[error("the export ZIP could not be written: {0}")]
    Zip(String),
}

// ---------------------------------------------------------------------------
// The runbook
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runbook {
    pub event_name: String,
    pub mode: String,
    pub state: String,
    pub exported_at: i64,
    pub timezone: String,
    pub schedule_version: u32,
    pub revealed: bool,
    pub participants: usize,
    pub tracks: usize,
    /// All rounds: Round 1 plus the rounds that pass each track on.
    pub rounds: u32,
    pub reveal_at: Option<i64>,
    pub settings: Vec<RunbookSetting>,
    pub deadlines: Vec<RunbookDeadline>,
    pub steps: Vec<RunbookStep>,
    pub recovery: Vec<RunbookRecovery>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunbookSetting {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunbookDeadline {
    /// The real round number: R1 is Round 1 (D-116).
    pub round: u32,
    pub phase: String,
    pub at: i64,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunbookStep {
    pub number: u32,
    pub title: String,
    /// When the step happens, in plain words.
    pub when: String,
    /// What the bot posts or sends at this step.
    pub bot: String,
    /// What the host does at this step.
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunbookRecovery {
    pub situation: String,
    pub action: String,
}

/// Read the runbook data for one event. This writes nothing.
pub fn runbook(db: &Db, event_id: &str, now: i64) -> Result<Runbook, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let tracks = TrackRepo::list_for_event(db.conn(), event_id)?;
    let plan = PlanRepo::latest(db.conn(), event_id)?;
    let rounds = RoundRepo::list_for_event(db.conn(), event_id)?;
    let revealed = matches!(event.state, EventState::Reveal | EventState::Archived);
    let exchange_rounds = plan
        .as_ref()
        .map(|plan| plan.rounds)
        .or(settings.rounds)
        .unwrap_or(tracks.len().saturating_sub(1) as u32);
    let reveal_at = EventRepo::reveal_at(db.conn(), event_id)?;

    let mut deadlines: Vec<RunbookDeadline> = rounds
        .iter()
        .filter_map(|round| {
            round.deadline_at.map(|at| RunbookDeadline {
                round: round.round_no,
                // D-116: Round 1 is a normal round; a queue event joins.
                phase: if round.kind == RoundKind::Seed {
                    round_1_label(settings.mode).to_string()
                } else if round.final_round {
                    "Final round".to_string()
                } else {
                    "Round".to_string()
                },
                at,
                status: round_status(round.status).to_string(),
            })
        })
        .collect();
    deadlines.sort_by_key(|deadline| deadline.round);

    let steps = runbook_steps(&settings, &rounds, reveal_at, exchange_rounds);
    let recovery = runbook_recovery(&settings);
    Ok(Runbook {
        event_name: event.name.clone(),
        mode: mode_label(settings.mode).to_string(),
        state: state_label(event.state).to_string(),
        exported_at: now,
        timezone: settings
            .host_timezone
            .clone()
            .filter(|zone| zone.parse::<Tz>().is_ok())
            .unwrap_or_else(|| "UTC".to_string()),
        schedule_version: plan.as_ref().map(|plan| plan.version).unwrap_or(0),
        revealed,
        participants: participants
            .iter()
            .filter(|participant| {
                !matches!(
                    participant.membership,
                    Membership::Left | Membership::Removed
                )
            })
            .count(),
        tracks: tracks.len(),
        rounds: exchange_rounds + 1,
        reveal_at,
        settings: runbook_settings(&settings, exchange_rounds),
        deadlines,
        steps,
        recovery,
    })
}

fn runbook_settings(settings: &EventSettings, exchange_rounds: u32) -> Vec<RunbookSetting> {
    let row = |label: &str, value: String| RunbookSetting {
        label: label.to_string(),
        value,
    };
    let rounds = match (settings.mode, exchange_rounds) {
        // D-116: the queue has no rounds; Round 1 is a normal round.
        (Mode::Queue, _) => "none: the queue offers each track as it frees up".to_string(),
        (Mode::Classic, 0) => "1 in total".to_string(),
        (Mode::Classic, rounds) => format!(
            "{} in total: Round 1 takes the first tracks; Rounds 2–{} pass each track on",
            rounds + 1,
            rounds + 1
        ),
    };
    vec![
        row("Mode", mode_label(settings.mode).to_string()),
        row("Rounds", rounds),
        row("Seed minimum", format!("{} seeds", settings.seed_min)),
        row(
            "Claim window",
            duration_with_seconds(settings.claim_window_secs),
        ),
        row(
            "Turn window",
            duration_with_seconds(settings.round_window_secs),
        ),
        row(
            "Final turn window",
            duration_with_seconds(settings.final_round_secs()),
        ),
        row(
            "Claim reminder",
            settings
                .claim_reminder_secs
                .map(duration_with_seconds)
                .unwrap_or_else(|| "off".to_string()),
        ),
        row("Extensions", extension_label(settings).to_string()),
        row("Auto-skip", auto_skip_label(settings)),
        row("Fill-in flow", fill_in_label(settings).to_string()),
        row(
            "Fill-in edit window",
            duration_with_seconds(settings.fill_in_window_secs),
        ),
        row(
            "Fill-in claim window",
            duration_with_seconds(settings.fill_in_claim_window_secs),
        ),
        row(
            "Starter pack",
            "optional; the bot sends it when you upload one".to_string(),
        ),
        row(
            "Files",
            format!(
                "up to {} MB; {}",
                settings.max_file_bytes / (1024 * 1024),
                settings.track_extensions().join(", ")
            ),
        ),
        row(
            "Host time zone",
            settings
                .host_timezone
                .clone()
                .unwrap_or_else(|| "UTC".to_string()),
        ),
    ]
}

/// The first step: "Round 1" in classic mode, "Joining" in queue mode (D-116).
fn round_1_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Classic => "Round 1",
        Mode::Queue => "Joining",
    }
}

fn runbook_steps(
    settings: &EventSettings,
    rounds: &[swap_db::EventRoundRecord],
    reveal_at: Option<i64>,
    exchange_rounds: u32,
) -> Vec<RunbookStep> {
    let deadline_of = |round: u32| {
        rounds
            .iter()
            .find(|round_record| round_record.round_no == round)
            .and_then(|round_record| round_record.deadline_at)
    };
    let mut steps = vec![
        RunbookStep {
            number: 1,
            title: "Setup".to_string(),
            when: match settings.mode {
                Mode::Classic => "Before Round 1 opens.".to_string(),
                Mode::Queue => "Before joining opens.".to_string(),
            },
            bot: "Sends the test DM when you ask. It sends nothing else yet.".to_string(),
            host: "Connect the bot. Map the announcement, reveal, and host channels. Create the event. Read the warnings."
                .to_string(),
        },
        RunbookStep {
            number: 2,
            title: round_1_label(settings.mode).to_string(),
            when: deadline_of(1)
                .map(|at| {
                    format!(
                        "The {} deadline is {}.",
                        round_1_label(settings.mode),
                        utc_iso(at)
                    )
                })
                .unwrap_or_else(|| format!("{} is not open yet.", round_1_label(settings.mode))),
            bot: format!(
                "Posts the join instruction in the announcement channel. {} It accepts {}+ seeds.",
                seed_instruction(settings),
                settings.seed_min
            ),
            // D-122: rounds mode closes Round 1, which also closes joining.
            host: match settings.mode {
                Mode::Queue => "Post and pin the join message. Watch the intake. Close joining after the deadline. A signup with no track is dropped and gets one DM.",
                Mode::Classic => "Post and pin the join message. Watch the intake. Close Round 1 after its deadline; this also closes joining. A signup with no Round 1 track is dropped and gets one DM.",
            }
            .to_string(),
        },
        // R4 host S2: Close Round 1 fixes the participants, so no step says
        // "lock the participants". The queue has no schedule.
        match settings.mode {
            Mode::Classic => RunbookStep {
                number: 3,
                title: "Build and lock the schedule".to_string(),
                when: "After Round 1 closes and before Round 2 opens.".to_string(),
                bot: "Posts that the event has started when you start it.".to_string(),
                host: "Build the schedule. Read the warnings. Lock the schedule, then start the event.".to_string(),
            },
            Mode::Queue => RunbookStep {
                number: 3,
                title: "Start the queue".to_string(),
                when: "After joining closes.".to_string(),
                bot: "Posts that the event has started and offers the tracks that arrived.".to_string(),
                host: "Press Start the queue. The queue has no schedule to build or lock.".to_string(),
            },
        },
    ];
    if settings.mode == Mode::Classic && exchange_rounds > 0 {
        let start = 2;
        let end = exchange_rounds + 1;
        for round in start..=end {
            let deadline = deadline_of(round)
                .map(|at| format!("The deadline is {}.", utc_iso(at)))
                .unwrap_or_else(|| {
                    format!(
                        "The round lasts {}.",
                        duration_with_seconds(settings.round_window_secs)
                    )
                });
            steps.push(RunbookStep {
                number: steps.len() as u32 + 1,
                title: format!("Round {round}"),
                when: deadline,
                bot: format!(
                    "Sends one offer DM for each turn. An offer stays open until the round deadline. Reminders go out at 50, 80, and 95 percent of the round. {}",
                    missed_turn_line(settings)
                ),
                host: "Watch the offers and claims. Answer each deadline decision: extend, skip, reassign, or wait. Record the reason for an override. Open the next round when this one is done.".to_string(),
            });
        }
    } else {
        steps.push(RunbookStep {
            number: steps.len() as u32 + 1,
            title: "Release batches".to_string(),
            when: settings
                .queue_release_time
                .clone()
                .map(|time| format!("Every day at {time} in the host time zone."))
                .unwrap_or_else(|| "On each release batch.".to_string()),
            bot: format!(
                "Sends one offer DM for each turn. The claim window is {}. A claim reminder follows {}. The second batch starts {} after the first offers.",
                duration_with_seconds(settings.claim_window_secs),
                settings
                    .claim_reminder_secs
                    .map(duration_with_seconds)
                    .unwrap_or_else(|| "never".to_string()),
                duration_with_seconds(settings.queue_wave_offset_secs)
            ),
            host: format!(
                "Run the batches. Help anyone who did not receive an offer. Answer each deadline decision. {}",
                missed_turn_line(settings)
            ),
        });
    }
    steps.push(RunbookStep {
        number: steps.len() as u32 + 1,
        title: "Reveal".to_string(),
        when: reveal_at
            .map(|at| format!("At the planned reveal time {}.", utc_iso(at)))
            .unwrap_or_else(|| "When you finish the release stream.".to_string()),
        bot: "Posts the reveal to the whole server: tracks, titles, credits, comments, and the schedule. Sends each participant a reveal DM.".to_string(),
        host: "Run the release stream first. Open the Reveal show tab. Turn on stream-safe mode. Then press Reveal.".to_string(),
    });
    steps.push(RunbookStep {
        number: steps.len() as u32 + 1,
        title: "After the event".to_string(),
        when: "After the reveal.".to_string(),
        bot: "Sends nothing.".to_string(),
        host: "Export the album ZIP, the keepsakes, and this runbook. Send the album link. Archive or delete data as your privacy note says.".to_string(),
    });
    steps
}

/// What happens to a missed turn, stated honestly (R4 host S2, D-117): the
/// host decides, unless the host turned on the auto-skip opt-in.
fn missed_turn_line(settings: &EventSettings) -> String {
    match settings.auto_skip_grace_hours {
        None => "At a deadline the bot asks you to decide; it never moves the event on by itself."
            .to_string(),
        Some(hours) => format!(
            "At a deadline the bot asks you to decide. Auto-skip is on: the bot skips a missed turn {} after its deadline.",
            crate::copy::hours(i64::from(hours))
        ),
    }
}

fn seed_instruction(settings: &EventSettings) -> String {
    let send = "send one track to the bot in a direct message";
    let opening = if settings.mode == Mode::Queue {
        "Joining is open."
    } else {
        "Round 1 is open."
    };
    format!(
        "{opening} Ask each person to {send} before the deadline. A starter pack, if you uploaded one, is in their DMs."
    )
}

fn runbook_recovery(settings: &EventSettings) -> Vec<RunbookRecovery> {
    let row = |situation: &str, action: String| RunbookRecovery {
        situation: situation.to_string(),
        action,
    };
    let unclaimed = match settings.mode {
        Mode::Queue => format!(
            "The claim window is {}. Then the offer returns to the queue, the person moves down the fill-in list, and you get a notice. The same person gets the track again only as a last resort.",
            duration_with_seconds(settings.claim_window_secs)
        ),
        Mode::Classic => "The offer stays open until the round deadline, with reminders. Then the person moves down the fill-in list, the track needs a fill-in, and you get a notice.".to_string(),
    };
    let mut rows = vec![
        row("An offer is not claimed", unclaimed),
        row(
            "A person editing skips",
            format!(
                "The track returns unchanged. Fill-in flow: {}. Never give the same track to the same person twice.",
                fill_in_label(settings)
            ),
        ),
        row(
            "A deadline passes",
            format!(
                "Extend, skip, reassign, or wait. {}",
                missed_turn_line(settings)
            ),
        ),
        row(
            "The bot goes offline",
            "Participants can still send DMs. The bot reads them on reconnect. Do not start a second bot session. Extend the deadlines by the outage time if you must.".to_string(),
        ),

        row(
            "A file looks malicious",
            "Do not distribute it. Warn the recipients. Keep the file for the report.".to_string(),
        ),
        row(
            "The data is lost",
            "Open Settings, then Backups and restore. Check the backup first. The restore check blocks every send until it ends.".to_string(),
        ),
        row(
            "A final audio file is missing",
            "The keepsake export refuses the whole batch and names the track. Restore the file or remove the turn before you export again.".to_string(),
        ),
        row(
            "Someone reveals the mapping early",
            "Stop. Tell the participants. Record what happened. Do not amplify it.".to_string(),
        ),
        row(
            "The bot token leaks",
            "Stop the bot. Rotate the token. Follow the security policy.".to_string(),
        ),
    ];
    // The queue has no schedule to repair (R4 host S2).
    if settings.mode == Mode::Classic {
        rows.insert(
            4,
            row(
                "The schedule no longer fits",
                "Repair the groups before the start. After the start, use fill-ins and move the round deadline.".to_string(),
            ),
        );
    }
    rows
}

fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Classic => "Classic",
        Mode::Queue => "Queue",
    }
}

fn state_label(state: EventState) -> &'static str {
    match state {
        EventState::Draft => "Draft",
        EventState::Signup => "Signup",
        EventState::ScheduleReview => "Schedule review",
        EventState::Active => "Active",
        EventState::Paused => "Paused",
        EventState::Reveal => "Reveal",
        EventState::Archived => "Archived",
    }
}

fn round_status(status: RoundStatus) -> &'static str {
    match status {
        RoundStatus::Planned => "planned",
        RoundStatus::Open => "open",
        RoundStatus::Closed => "closed",
        RoundStatus::Cancelled => "cancelled",
    }
}

fn extension_label(settings: &EventSettings) -> &'static str {
    match settings.extension_policy {
        crate::settings::ExtensionPolicy::AskHost => "every request asks you",
        crate::settings::ExtensionPolicy::AutoFirstSixHours => {
            "the first request of up to 6 hours is approved at once; later requests ask you"
        }
    }
}

fn auto_skip_label(settings: &EventSettings) -> String {
    match settings.auto_skip_grace_hours {
        None => "off; you decide every missed turn".to_string(),
        Some(hours) => format!(
            "a missed turn is skipped {} after its deadline",
            crate::copy::hours(i64::from(hours))
        ),
    }
}

fn fill_in_label(settings: &EventSettings) -> &'static str {
    match settings.fill_in_flow {
        crate::settings::FillInFlow::HostAppoints => "you appoint one eligible fill-in",
        crate::settings::FillInFlow::AutoChain => {
            "the bot offers up to three eligible fill-ins, one at a time, and the first claim wins"
        }
        crate::settings::FillInFlow::HostList => {
            "the bot offers the slot down your list, one person at a time"
        }
    }
}

/// When to use the runbook (D-121). The Exports card shows the same sentence.
pub const RUNBOOK_WHEN: &str = "Use the runbook when you plan or run the event offline: it lists the settings, the steps, and what to do when something fails.";

/// The Markdown runbook.
pub fn runbook_markdown(runbook: &Runbook) -> String {
    let mut text = String::new();
    text.push_str(&format!("# Runbook — {}\n\n", runbook.event_name));
    text.push_str(RUNBOOK_WHEN);
    text.push_str("\n\n");
    text.push_str(
        "Host-only. Built from this computer's event database.\n\
         It names no participant, no seed owner, and no track title before the reveal.\n\
         The host can open it on a shared screen.\n\n",
    );
    text.push_str("## At a glance\n\n");
    text.push_str(&format!("- Mode: {}\n", runbook.mode));
    text.push_str(&format!("- State: {}\n", runbook.state));
    // A queue has no rounds: one line, not two answers.
    if runbook.mode != "Queue" {
        text.push_str(&format!("- Rounds: {}\n", runbook.rounds));
    }
    text.push_str(&format!("- Tracks: {}\n", runbook.tracks));
    text.push_str(&format!("- Participants: {}\n", runbook.participants));
    text.push_str(&format!(
        "- Schedule version: {}\n",
        runbook.schedule_version
    ));
    if let Some(at) = runbook.reveal_at {
        text.push_str(&format!("- Planned reveal: {}\n", utc_iso(at)));
    }
    text.push_str(&format!(
        "- Built: {} ({})\n\n",
        utc_iso(runbook.exported_at),
        runbook.timezone
    ));

    text.push_str("## Settings\n\n| Setting | Value |\n|---|---|\n");
    for setting in &runbook.settings {
        text.push_str(&format!(
            "| {} | {} |\n",
            markdown_cell(&setting.label),
            markdown_cell(&setting.value)
        ));
    }

    text.push_str("\n## Deadlines\n\n");
    if runbook.deadlines.is_empty() {
        text.push_str(
            "No round deadline is stored yet. The settings above give the planned lengths.\n",
        );
    } else {
        text.push_str("| Round | Phase | Deadline (UTC) | Deadline (local) | Status |\n|---|---|---|---|---|\n");
        for deadline in &runbook.deadlines {
            text.push_str(&format!(
                "| R{} | {} | {} | {} | {} |\n",
                deadline.round,
                markdown_cell(&deadline.phase),
                utc_iso(deadline.at),
                local_time(deadline.at, &runbook.timezone),
                deadline.status
            ));
        }
    }

    text.push_str("\n## Phase plan\n");
    for step in &runbook.steps {
        text.push_str(&format!(
            "\n### {}. {}\n\n- When: {}\n- Bot: {}\n- Host: {}\n",
            step.number, step.title, step.when, step.bot, step.host
        ));
    }

    text.push_str("\n## Recovery\n\n| Situation | Action |\n|---|---|\n");
    for recovery in &runbook.recovery {
        text.push_str(&format!(
            "| {} | {} |\n",
            markdown_cell(&recovery.situation),
            markdown_cell(&recovery.action)
        ));
    }
    text.push_str(
        "\nThe app writes this runbook with the album export. It never contains a bot token.\n",
    );
    text
}

/// The printable runbook. It has no script and no remote asset.
pub fn runbook_html(runbook: &Runbook) -> String {
    let mut settings = String::new();
    for setting in &runbook.settings {
        settings.push_str(&format!(
            "<tr><th>{}</th><td>{}</td></tr>\n",
            escape(&setting.label),
            escape(&setting.value)
        ));
    }
    let mut deadlines = String::new();
    for deadline in &runbook.deadlines {
        deadlines.push_str(&format!(
            "<tr><td class=\"num\">R{}</td><td>{}</td><td class=\"mono\">{}</td>\
             <td class=\"nowrap\">{}</td><td>{}</td></tr>\n",
            deadline.round,
            escape(&deadline.phase),
            escape(&utc_iso(deadline.at)),
            escape(&local_time(deadline.at, &runbook.timezone)),
            escape(&deadline.status)
        ));
    }
    let deadlines_block = if runbook.deadlines.is_empty() {
        "<p>No round deadline is stored yet. The settings table gives the planned lengths.</p>\n"
            .to_string()
    } else {
        format!(
            "<table><thead><tr><th class=\"num\">Round</th><th>Phase</th>\
             <th>Deadline (UTC)</th><th>Deadline (local)</th><th>Status</th></tr></thead>\
             <tbody>\n{deadlines}</tbody></table>\n"
        )
    };
    let mut steps = String::new();
    for step in &runbook.steps {
        steps.push_str(&format!(
            "<section class=\"step\"><h2>{}. {}</h2>\
             <p><strong>When.</strong> {}</p>\
             <p><strong>Bot.</strong> {}</p>\
             <p><strong>Host.</strong> {}</p></section>\n",
            step.number,
            escape(&step.title),
            escape(&step.when),
            escape(&step.bot),
            escape(&step.host)
        ));
    }
    let mut recovery = String::new();
    for row in &runbook.recovery {
        recovery.push_str(&format!(
            "<tr><th>{}</th><td>{}</td></tr>\n",
            escape(&row.situation),
            escape(&row.action)
        ));
    }
    let reveal = runbook
        .reveal_at
        .map(|at| format!("<li>Planned reveal: {}</li>", escape(&utc_iso(at))))
        .unwrap_or_default();
    format!(
        "<!doctype html>
<html lang=\"en\">
<head>
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>Runbook · {event}</title>
<style>
:root {{ color-scheme: light; }}
* {{ box-sizing: border-box; }}
body {{ margin: 0; padding: 32px; color: #141414; background: #fff;
  font: 14px/1.5 system-ui, -apple-system, \"Segoe UI\", sans-serif; }}
header {{ border-bottom: 3px solid #141414; padding-bottom: 14px; margin-bottom: 18px; }}
h1 {{ margin: 0 0 4px; font-size: 24px; line-height: 1.2; }}
h2 {{ margin: 22px 0 6px; font-size: 16px; }}
p {{ margin: 4px 0; }}
.subtitle {{ margin: 0; color: #444; }}
.host-only {{ margin: 10px 0 0; padding: 8px 10px; border: 1px solid #bdbdbd;
  background: #f7f7f7; font-size: 12px; }}
ul.glance {{ margin: 12px 0 0; padding-left: 18px; }}
table {{ width: 100%; border-collapse: collapse; font-size: 12px; margin: 8px 0 4px; }}
thead {{ display: table-header-group; }}
th {{ text-align: left; padding: 6px 8px; border-bottom: 2px solid #141414;
  background: #f2f2f2; font-size: 11px; }}
td {{ padding: 6px 8px; border-bottom: 1px solid #d8d8d8; vertical-align: top; }}
tbody tr:nth-child(even) {{ background: #fafafa; }}
.step {{ break-inside: avoid; }}
.mono {{ font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }}
.num {{ text-align: right; font-variant-numeric: tabular-nums; }}
.nowrap {{ white-space: nowrap; }}
footer {{ margin-top: 18px; color: #555; font-size: 12px; }}
@page {{ size: A4; margin: 14mm; }}
@media print {{
  body {{ padding: 0; font-size: 10pt; }}
  header {{ break-after: avoid; }}
  tr {{ break-inside: avoid; }}
  thead {{ display: table-header-group; }}
}}
</style>
</head>
<body>
<header>
<h1>Runbook</h1>
<p class=\"subtitle\">{event}</p>
<p>{when}</p>
<p class=\"host-only\">Host-only. It names no participant, no seed owner, and no track title
before the reveal. You can open it on a shared screen.</p>
</header>
<ul class=\"glance\">
<li>Mode: {mode}</li>
<li>State: {state}</li>
{rounds_line}
<li>Tracks: {tracks}</li>
<li>Participants: {participants}</li>
<li>Schedule version: {version}</li>
{reveal}
<li>Built: {exported} ({zone})</li>
</ul>
<h2>Settings</h2>
<table><tbody>
{settings}</tbody></table>
<h2>Deadlines</h2>
{deadlines_block}
<h2>Phase plan</h2>
{steps}
<h2>Recovery</h2>
<table><tbody>
{recovery}</tbody></table>
<footer>Built from the local event database. It never contains a bot token.</footer>
</body>
</html>
",
        event = escape(&runbook.event_name),
        when = escape(RUNBOOK_WHEN),
        mode = escape(&runbook.mode),
        state = escape(&runbook.state),
        rounds_line = if runbook.mode == "Queue" {
            String::new()
        } else {
            format!("<li>Rounds: {}</li>", runbook.rounds)
        },
        tracks = runbook.tracks,
        participants = runbook.participants,
        version = runbook.schedule_version,
        reveal = reveal,
        exported = escape(&utc_iso(runbook.exported_at)),
        zone = escape(&runbook.timezone),
        settings = settings,
        deadlines_block = deadlines_block,
        steps = steps,
        recovery = recovery,
    )
}

/// The Markdown and printable runbook as one ZIP.
pub fn runbook_zip(db: &Db, event_id: &str, now: i64) -> Result<Vec<u8>, ExportError> {
    let data = runbook(db, event_id, now)?;
    let slug = file_slug(&data.event_name);
    zip_bytes(vec![
        ZipEntry {
            name: format!("{slug}-runbook.md"),
            bytes: runbook_markdown(&data).into_bytes(),
        },
        ZipEntry {
            name: format!("{slug}-runbook.html"),
            bytes: runbook_html(&data).into_bytes(),
        },
    ])
}

// ---------------------------------------------------------------------------
// The personal keepsakes
// ---------------------------------------------------------------------------

/// One person's folder in the keepsake ZIP. The host uses `user_id` and
/// `display_name` to choose the recipient; neither value is in the ZIP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepsakeFolder {
    pub folder: String,
    pub user_id: String,
    pub display_name: String,
    pub tracks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepsakeBatch {
    pub folders: Vec<KeepsakeFolder>,
    pub zip: Vec<u8>,
}

/// Build one ZIP of per-person folders. Every folder holds a Markdown page,
/// the person's own submitted files, and the final audio of the tracks they
/// worked on. The whole batch fails when a final audio file is missing.
pub fn keepsakes(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    now: i64,
) -> Result<KeepsakeBatch, ExportError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    let revealed = matches!(event.state, EventState::Reveal | EventState::Archived);
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let tracks = TrackRepo::list_for_event(db.conn(), event_id)?;
    // MSW-127: a quarantined version is out of the keepsakes. `live` holds the
    // versions that stay; `hidden` holds the ones the host took out, so the
    // page can leave a turn out without failing the batch.
    let mut files: HashMap<String, Vec<FileRecord>> = HashMap::new();
    let mut hidden: HashMap<String, Vec<FileRecord>> = HashMap::new();
    for track in &tracks {
        let all = FileRepo::list_for_track(db.conn(), event_id, &track.code)?;
        let live = FileRepo::list_live_for_track(db.conn(), event_id, &track.code)?;
        hidden.insert(
            track.code.clone(),
            all.into_iter()
                .filter(|file| !live.iter().any(|kept| kept.version == file.version))
                .collect(),
        );
        files.insert(track.code.clone(), live);
    }
    // Titles and names only leave the database after the reveal. Before it,
    // the package must stand alone without help from the reveal package.
    // D-141: a hidden credit is not a name, so its track is untitled.
    let hidden_credits = HiddenCreditRepo::list_for_event(db.conn(), event_id)?;
    let labels: HashMap<String, String> = tracks
        .iter()
        .map(|track| {
            let label = if hidden_credits.iter().any(|id| id == &track.owner_id) {
                "Untitled track".to_string()
            } else {
                crate::copy::track_label(db.conn(), event_id, &track.code)
            };
            (track.code.clone(), label)
        })
        .collect();
    let credits = if revealed {
        let package = crate::engine::reveal_package(db, event_id)?;
        let mut map = HashMap::new();
        for track in package.album {
            let editors = track
                .credits
                .iter()
                .filter(|entry| entry.status == AssignmentStatus::Submitted)
                .map(|entry| {
                    if entry.fill_in {
                        format!("{} (stepped in)", entry.display_name)
                    } else {
                        entry.display_name.clone()
                    }
                })
                .collect();
            map.insert(
                track.track_code.clone(),
                TrackCredit {
                    title: track.title.clone(),
                    seed_owner: track.seed_owner_name.clone(),
                    editors,
                },
            );
        }
        Some(map)
    } else {
        None
    };

    let mut missing_final: Vec<String> = Vec::new();
    let mut missing_own: Vec<(String, String)> = Vec::new();
    let mut plans: Vec<PersonPlan> = Vec::new();
    for participant in &participants {
        let mut rows: Vec<&AssignmentRecord> = assignments
            .iter()
            .filter(|assignment| {
                assignment.participant_id == participant.user_id
                    && assignment.status == AssignmentStatus::Submitted
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        rows.sort_by_key(|assignment| (assignment.round, assignment.track_code.clone()));
        let mut turns = Vec::new();
        for assignment in rows {
            let versions = files.get(&assignment.track_code);
            let own = versions
                .and_then(|versions| {
                    versions
                        .iter()
                        .filter(|file| file.holder_id == participant.user_id)
                        .max_by_key(|file| (file.version, file.created_at))
                })
                .cloned();
            let final_file = versions
                .and_then(|versions| {
                    versions
                        .iter()
                        .max_by_key(|file| (file.version, file.created_at))
                })
                .cloned();
            // MSW-127: a version that the host quarantined leaves no turn
            // behind. An empty track is a hole, not a missing file.
            let hidden_rows = hidden.get(&assignment.track_code);
            let track_empty = versions.is_some_and(Vec::is_empty)
                && hidden_rows.is_some_and(|rows| !rows.is_empty());
            let own_hidden = hidden_rows.is_some_and(|rows| {
                rows.iter()
                    .any(|file| file.holder_id == participant.user_id)
            });
            if track_empty || (own_hidden && own.is_none()) {
                continue;
            }
            if final_file.is_none() && !missing_final.contains(&assignment.track_code) {
                missing_final.push(assignment.track_code.clone());
            }
            if own.is_none() {
                missing_own.push((
                    crate::copy::track_label(db.conn(), event_id, &assignment.track_code),
                    crate::copy::turn_name(db.conn(), assignment).your(),
                ));
            }
            if let (Some(own), Some(final_file)) = (own, final_file) {
                // The number the bot used in every message. A queue counts
                // claims, so a skipped turn still has its number.
                let turn_no = if settings.mode == Mode::Queue {
                    crate::copy::queue_turn_number(&assignments, assignment).unwrap_or(0)
                } else {
                    assignment.round + 2
                };
                turns.push(PersonTurn {
                    assignment: assignment.clone(),
                    own,
                    final_file,
                    turn_no,
                });
            }
        }
        plans.push(PersonPlan {
            folder: String::new(),
            user_id: participant.user_id.clone(),
            display_name: participant.display_name.clone(),
            turns,
        });
    }

    if !missing_final.is_empty() {
        missing_final.sort();
        missing_final.dedup();
        // D-113: the host reads the owner's track, never an internal code.
        let labels: Vec<String> = missing_final
            .iter()
            .map(|code| crate::copy::track_label(db.conn(), event_id, code))
            .collect();
        return Err(ExportError::MissingFinalAudio {
            tracks: labels.join(", "),
        });
    }
    if let Some((track, turn)) = missing_own.into_iter().next() {
        return Err(ExportError::MissingOwnFile { track, turn });
    }

    // The ZIP is handed to one person at a time, but it holds every folder.
    // Before the reveal the folder names are neutral, so the batch leaks no
    // name when the host opens or forwards it.
    let mut used: Vec<String> = Vec::new();
    for (index, plan) in plans.iter_mut().enumerate() {
        let base = if revealed {
            let slug = file_slug(&plan.display_name);
            if slug == "event" {
                "participant".to_string()
            } else {
                slug
            }
        } else {
            format!("keepsake-{:02}", index + 1)
        };
        let mut name = base.clone();
        let mut suffix = 2;
        while used.contains(&name) {
            name = format!("{base}-{suffix}");
            suffix += 1;
        }
        used.push(name.clone());
        plan.folder = name;
    }

    let mut entries = Vec::new();
    let mut folders = Vec::new();
    for plan in &plans {
        let page = keepsake_markdown(
            &event.name,
            settings.mode,
            now,
            settings.host_timezone.as_deref().unwrap_or("UTC"),
            &plan.turns,
            credits.as_ref(),
            revealed,
            &labels,
        );
        entries.push(ZipEntry {
            name: format!("{}/README.md", plan.folder),
            bytes: page.into_bytes(),
        });
        for (index, turn) in plan.turns.iter().enumerate() {
            let position = index + 1;
            let code = &turn.assignment.track_code;
            let label = entry_label(revealed, position, code, &labels);
            let part = crate::copy::file_part(&label, "track");
            let turn_no = turn.turn_no;
            let mark = if settings.mode == Mode::Queue {
                format!("T{turn_no}")
            } else {
                format!("R{turn_no}")
            };
            let final_name = format!(
                "{}/finals/{:02}_{}.{}",
                plan.folder, position, part, turn.final_file.extension
            );
            entries.push(ZipEntry {
                name: final_name,
                bytes: store.read(&turn.final_file.sha256)?,
            });
            if turn.own.sha256 != turn.final_file.sha256 {
                entries.push(ZipEntry {
                    name: format!(
                        "{}/turns/{:02}_{}_{}_you.{}",
                        plan.folder, position, part, mark, turn.own.extension
                    ),
                    bytes: store.read(&turn.own.sha256)?,
                });
            }
        }
        folders.push(KeepsakeFolder {
            folder: plan.folder.clone(),
            user_id: plan.user_id.clone(),
            display_name: plan.display_name.clone(),
            tracks: plan
                .turns
                .iter()
                .map(|turn| turn.assignment.track_code.clone())
                .collect(),
        });
    }
    let zip = zip_bytes(entries)?;
    Ok(KeepsakeBatch { folders, zip })
}

struct PersonPlan {
    folder: String,
    user_id: String,
    display_name: String,
    turns: Vec<PersonTurn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PersonTurn {
    assignment: AssignmentRecord,
    own: FileRecord,
    final_file: FileRecord,
    /// The turn number that the person read in the bot's messages.
    turn_no: u32,
}

struct TrackCredit {
    title: Option<String>,
    seed_owner: String,
    editors: Vec<String>,
}

/// The personal page. It names only this person's tracks before the reveal.
#[allow(clippy::too_many_arguments)]
fn keepsake_markdown(
    event_name: &str,
    mode: Mode,
    now: i64,
    timezone: &str,
    turns: &[PersonTurn],
    credits: Option<&HashMap<String, TrackCredit>>,
    revealed: bool,
    labels: &HashMap<String, String>,
) -> String {
    let mut text = format!("# Keepsake — {event_name}\n\n");
    text.push_str("This folder is your personal copy of the event. It contains your own turns.\n");
    text.push_str(&format!("Built: {}.\n\n", local_time(now, timezone)));
    text.push_str("## Your turns\n\n");
    let turn_word = if mode == Mode::Queue { "Turn" } else { "Round" };
    text.push_str(&format!(
        "| {turn_word} | Track | Your file | Your version |\n|---|---|---|---|\n"
    ));
    let mut final_lines = Vec::new();
    for (index, turn) in turns.iter().enumerate() {
        let position = index + 1;
        let code = &turn.assignment.track_code;
        let label = entry_label(revealed, position, code, labels);
        let part = crate::copy::file_part(&label, "track");
        // A queue has no rounds: the person saw "your turn N", so the row and
        // the file name use that number.
        let turn_no = turn.turn_no;
        let mark = if mode == Mode::Queue {
            format!("T{turn_no}")
        } else {
            format!("R{turn_no}")
        };
        let your_file = if turn.own.sha256 == turn.final_file.sha256 {
            format!("finals/{position:02}_{part}.{}", turn.final_file.extension)
        } else {
            format!(
                "turns/{position:02}_{part}_{mark}_you.{}",
                turn.own.extension
            )
        };
        text.push_str(&format!(
            "| {} | {} | {} | {} |\n",
            turn_no, label, your_file, turn.own.version
        ));
        final_lines.push(format!(
            "- `finals/{position:02}_{part}.{}` — the final version of {label}.",
            turn.final_file.extension
        ));
    }
    // MSW-118: the keepsake says when the host imported the person's file.
    let imported: Vec<String> = turns
        .iter()
        .enumerate()
        .filter(|(_, turn)| turn.own.source == "host_import")
        .map(|(index, turn)| entry_label(revealed, index + 1, &turn.assignment.track_code, labels))
        .collect();
    if !imported.is_empty() {
        text.push_str(&format!(
            "\nThe host imported your file for {}. The credit is yours.\n",
            imported.join(", ")
        ));
    }
    text.push_str("\n## Final tracks\n\n");
    text.push_str(&final_lines.join("\n"));
    text.push_str("\n\n## Credits\n\n");
    match credits {
        None => text.push_str(
            "Names, titles, and credits unlock at the reveal. Until then, this page names nobody and no title.\n",
        ),
        Some(credits) => {
            for (index, turn) in turns.iter().enumerate() {
                let code = &turn.assignment.track_code;
                if let Some(credit) = credits.get(code) {
                    let label = entry_label(revealed, index + 1, code, labels);
                    let title = credit
                        .title
                        .clone()
                        .unwrap_or_else(|| "Untitled".to_string());
                    text.push_str(&format!("### {label} — {title}\n\n"));
                    let started_by = if credit.seed_owner == crate::blocks::HIDDEN_CREDIT_NAME {
                        "a removed participant".to_string()
                    } else {
                        credit.seed_owner.clone()
                    };
                    text.push_str(&format!("Started by {started_by}."));
                    if credit.editors.is_empty() {
                        text.push('\n');
                    } else {
                        text.push_str(&format!(" Edited by {}.\n", credit.editors.join(", ")));
                    }
                    text.push('\n');
                }
            }
        }
    }
    text
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

/// An instant as an RFC 3339 UTC string, for a file that a person reads.
#[must_use]
pub fn utc_iso(seconds: i64) -> String {
    DateTime::<Utc>::from_timestamp(seconds, 0)
        .map(|instant| instant.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

/// An instant in the event zone as `YYYY-MM-DD HH:MM`, for a file that a
/// person reads. An unknown zone falls back to UTC.
#[must_use]
pub fn local_time(seconds: i64, timezone: &str) -> String {
    let zone: Tz = timezone.parse().unwrap_or(chrono_tz::UTC);
    DateTime::<Utc>::from_timestamp(seconds, 0)
        .map(|instant| {
            instant
                .with_timezone(&zone)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn duration_with_seconds(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{days} day{}", plural(days)));
    }
    if hours > 0 {
        parts.push(format!("{hours} hour{}", plural(hours)));
    }
    if minutes > 0 && days == 0 {
        parts.push(format!("{minutes} minute{}", plural(minutes)));
    }
    if parts.is_empty() {
        parts.push("less than a minute".to_string());
    }
    format!("{} ({seconds} s)", parts.join(" "))
}

fn plural(value: i64) -> &'static str {
    if value == 1 { "" } else { "s" }
}

fn markdown_cell(value: &str) -> String {
    value.replace('|', "\\|").replace('\n', " ")
}

/// A participant-facing label for one position. Before the reveal it is the
/// neutral position; after it, the owner's track label (D-113: no track code
/// leaves a participant-facing export).
fn entry_label(
    revealed: bool,
    position: usize,
    code: &str,
    labels: &HashMap<String, String>,
) -> String {
    if revealed {
        labels
            .get(code)
            .cloned()
            .unwrap_or_else(|| format!("Track {position}"))
    } else {
        format!("Track {position}")
    }
}

fn file_slug(name: &str) -> String {
    let mut slug = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "event".to_string()
    } else {
        slug
    }
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
