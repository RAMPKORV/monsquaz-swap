//! Event lifecycle: create, sign-up, the pack, roster lock, availability, and start.

use swap_core::{
    AssignmentStatus, EventState, Membership, Readiness, Role, RoundKind, RoundStatus,
};
use swap_db::{
    AssignmentRepo, AuditRepo, AvailabilityRecord, AvailabilityRepo, Connection, Db, EventRecord,
    EventRepo, EventRoundRecord, LateSeedRepo, MetaRepo, PackRecord, PackRepo, ParticipantRecord,
    ParticipantRepo, PlanRepo, RoundRepo, TrackRepo,
};
use swap_files::{BlobStore, FileError, MODULE_EXTENSIONS};

use super::{
    EngineError, QueueWaveOutcome, begin, begin_transition, commit, dispatch_queue_wave_in,
    is_safe_id, load_event, parse_settings, paused_signup_in, plan_roster, queue_release_stop_key,
    queue_tracks_out_in, require_seed_state, require_state, start_queue_title_round_in,
    validate_plan_assignments,
};
use crate::delivery::enqueue_effect;
use crate::effects::Effect;
use crate::ids::random_hex_128;
use crate::settings::{EventSettings, Mode};
use crate::status_post;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockOutcome {
    pub active: usize,
    /// Signups with no Round 1 track. The lock drops them (D-117).
    pub dropped: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartOutcome {
    pub plan_version: u32,
    pub effects: Vec<Effect>,
}

pub fn create_event(
    db: &Db,
    id: &str,
    name: &str,
    seed: u64,
    settings: &EventSettings,
    now: i64,
) -> Result<(), EngineError> {
    create_event_with_secret(db, id, name, seed, settings, None, now)
}

/// Create an event with a caller-supplied 128-bit secret. Tests use a fixed
/// secret to keep a plan reproducible. Production uses a random secret.
pub fn create_event_with_secret(
    db: &Db,
    id: &str,
    name: &str,
    seed: u64,
    settings: &EventSettings,
    secret_hex: Option<&str>,
    now: i64,
) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    create_event_in(&transaction, id, name, seed, settings, secret_hex, now)?;
    commit(transaction)
}

/// Create an event inside the caller's transaction, so the host can add its
/// audit entry and the current-event mark in the same commit (MSW-147).
pub fn create_event_in(
    conn: &Connection,
    id: &str,
    name: &str,
    seed: u64,
    settings: &EventSettings,
    secret_hex: Option<&str>,
    now: i64,
) -> Result<(), EngineError> {
    if !is_safe_id(id) {
        return Err(EngineError::InvalidEventId);
    }
    if name.trim().is_empty() {
        return Err(EngineError::EmptyEventName);
    }
    settings.validate()?;
    if EventRepo::get(conn, id)?.is_some() {
        return Err(EngineError::EventExists(id.to_string()));
    }
    // Generate the secret before the first write, so a random failure leaves
    // no event without a secret.
    let generated_secret;
    let secret = match secret_hex {
        Some(secret) => secret,
        None => {
            generated_secret = random_hex_128()?;
            generated_secret.as_str()
        }
    };
    EventRepo::insert(
        conn,
        &EventRecord {
            id: id.to_string(),
            name: name.trim().to_string(),
            state: EventState::Draft,
            seed,
            settings_json: serde_json::to_string(settings)?,
            created_at: now,
            updated_at: now,
        },
    )?;
    EventRepo::set_secret_hex(conn, id, secret)?;
    EventRepo::set_round_model(conn, id, 1)?;
    Ok(())
}

pub fn signup(
    db: &Db,
    event_id: &str,
    user_id: &str,
    display_name: &str,
    timezone: &str,
    max_handoffs: u32,
    now: i64,
) -> Result<(), EngineError> {
    // D-110: a blocked person cannot sign up.
    if crate::blocks::is_blocked(db.conn(), event_id, user_id)? {
        return Err(EngineError::Blocked);
    }
    let event = load_event(db, event_id)?;
    // D-126: a paused signup keeps taking new people, because the pause
    // freezes the clock and not the seed round.
    let paused_signup = paused_signup_in(db.conn(), event_id, event.state)?;
    if event.state != EventState::Signup && !paused_signup {
        require_seed_state(&event, "signup")?;
    }
    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::Signup
        && !paused_signup_in(&transaction, event_id, current.state)?
    {
        require_seed_state(&current, "signup")?;
    }
    if let Some(mut existing) = ParticipantRepo::get(&transaction, event_id, user_id)? {
        match existing.membership {
            Membership::SignedUp => {
                existing.display_name = display_name.to_string();
                existing.timezone = timezone.to_string();
                existing.max_handoffs = max_handoffs;
                existing.updated_at = now;
                ParticipantRepo::upsert(&transaction, &existing)?;
                commit(transaction)?;
                status_post::refresh_quietly(db, event_id, None, now);
                return Ok(());
            }
            Membership::Seeded | Membership::Active => return Err(EngineError::AlreadySeeded),
            Membership::Left => return Err(EngineError::ParticipantLeft),
            Membership::Removed => return Err(EngineError::ParticipantRemoved),
        }
    }
    ParticipantRepo::upsert(
        &transaction,
        &ParticipantRecord {
            event_id: event_id.to_string(),
            user_id: user_id.to_string(),
            display_name: display_name.to_string(),
            role: Role::Participant,
            membership: Membership::SignedUp,
            readiness: Readiness::Ready,
            timezone: timezone.to_string(),
            max_handoffs,
            created_at: now,
            updated_at: now,
        },
    )?;
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackOutcome {
    pub id: String,
    pub sha256: String,
    pub size: u64,
    /// The format of a module template starter file (D-087).
    pub track_format: Option<String>,
}

/// The file extensions a starter pack accepts (D-044, D-087). D-117: a pack is
/// "pack or no pack"; one list covers a template, samples, or a reference.
const PACK_EXTENSIONS: &[&str] = &[
    "zip", "it", "mptm", "xm", "mod", "s3m", "mtm", "669", "far", "wav", "flac", "mp3", "ogg",
];

/// The lower-case extension of a pack file name, or an empty string.
fn pack_extension(filename: &str) -> String {
    filename
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default()
}

/// The distinct module formats inside a zip, in the order that they appear.
/// A template pack holds one module format (D-087).
fn zip_module_formats(bytes: &[u8]) -> Result<Vec<String>, EngineError> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| EngineError::PackZipUnreadable)?;
    let mut formats: Vec<String> = Vec::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|_| EngineError::PackZipUnreadable)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|_| EngineError::PackZipUnreadable)?
            .to_string();
        let extension = pack_extension(&name);
        if MODULE_EXTENSIONS.contains(&extension.as_str()) && !formats.contains(&extension) {
            formats.push(extension);
        }
    }
    Ok(formats)
}

/// Upload or replace the starter pack before Round 1 opens. The bytes stay in the
/// local content store. The UI receives the opaque pack id and the hash, never
/// the bytes or an absolute path.
pub fn upload_pack(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    filename: &str,
    bytes: &[u8],
    now: i64,
) -> Result<PackOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    if bytes.is_empty() {
        return Err(EngineError::File(FileError::Empty));
    }
    if bytes.len() as u64 > swap_files::DEFAULT_MAX_SIZE {
        return Err(EngineError::File(FileError::TooLarge {
            size: bytes.len() as u64,
            max: swap_files::DEFAULT_MAX_SIZE,
        }));
    }
    let extension = pack_extension(filename);
    if !PACK_EXTENSIONS.contains(&extension.as_str()) {
        return Err(EngineError::PackTypeRejected { extension });
    }
    // D-087: a module template sets the one track format: a module file, or a
    // zip with one module format. A zip of samples or an audio reference
    // leaves the saved file types in place.
    let track_format = if extension == "zip" {
        let formats = zip_module_formats(bytes)?;
        if formats.len() > 1 {
            return Err(EngineError::PackTwoFormats {
                first: formats[0].clone(),
                second: formats[1].clone(),
            });
        }
        formats.into_iter().next()
    } else if MODULE_EXTENSIONS.contains(&extension.as_str()) {
        Some(extension.clone())
    } else {
        None
    };
    if let Some(pack) = PackRepo::get_for_event(db.conn(), event_id)?
        && let Some(locked_at) = pack.locked_at
    {
        return Err(EngineError::PackLocked { locked_at });
    }
    if event.state != EventState::Draft {
        return Err(EngineError::PackSeedRoundOpen);
    }
    let blob = store.store(bytes)?;
    let id = format!("p{}", &blob.sha256[..16]);
    let transaction = begin(db)?;
    PackRepo::delete_for_event(&transaction, event_id)?;
    let mut updated = settings;
    updated.track_format = track_format.clone();
    EventRepo::set_setup(
        &transaction,
        event_id,
        &event.name,
        &serde_json::to_string(&updated)?,
        now,
    )?;
    PackRepo::insert(
        &transaction,
        &PackRecord {
            id: id.clone(),
            event_id: event_id.to_string(),
            filename: filename.to_string(),
            sha256: blob.sha256.clone(),
            size: blob.size,
            storage_path: blob.relative_path.clone(),
            created_at: now,
            locked_at: None,
        },
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Pack uploaded",
        Some(&id),
        &serde_json::json!({
            "filename": filename,
            "sha256": blob.sha256,
            "size": blob.size,
            "trackFormat": track_format,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(PackOutcome {
        id,
        sha256: blob.sha256,
        size: blob.size,
        track_format,
    })
}

/// The pack that the event uses: the uploaded pack, if any (D-117).
pub(crate) fn event_pack(
    conn: &Connection,
    event_id: &str,
) -> Result<Option<PackRecord>, EngineError> {
    Ok(PackRepo::get_for_event(conn, event_id)?)
}

/// The file formats that a seed may use, as one phrase: `.it`, `.it or .xm`,
/// or `.it, .xm, or .mod`.
fn format_list(extensions: &[String]) -> String {
    match extensions {
        [] => "a tracker module".to_string(),
        [only] => format!(".{only}"),
        [first, second] => format!(".{first} or .{second}"),
        rest => {
            let (last, earlier) = rest.split_last().expect("the list has a last item");
            let earlier = earlier
                .iter()
                .map(|extension| format!(".{extension}"))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{earlier}, or .{last}")
        }
    }
}

/// The caption of the pack DM. A first-timer reads the job in order: open the
/// zip, make a track, export it in one named format, send that file. A
/// reference track asks for its style, not its audio. The seed deadline is
/// only a future action while it is in the future.
/// The delivered name of the starter pack for one person (D-116, R4
/// participant S6): `<Event>-R1-<Name>.<ext>` in rounds mode.
pub(crate) fn delivered_pack_name(
    conn: &swap_db::Connection,
    event: &swap_db::EventRecord,
    user_id: &str,
    pack_filename: &str,
) -> Result<String, EngineError> {
    let queue = parse_settings(event)?.mode == crate::settings::Mode::Queue;
    let name = ParticipantRepo::get(conn, &event.id, user_id)?
        .map(|participant| participant.display_name)
        .unwrap_or_default();
    Ok(crate::copy::pack_file_name(
        &event.name,
        queue,
        &name,
        pack_filename,
    ))
}

pub(crate) fn pack_caption(
    filename: &str,
    deadline_at: i64,
    now: i64,
    extensions: &[String],
) -> String {
    let send = if deadline_at > now {
        format!("Send the file here before <t:{deadline_at}:f>, not the zip.")
    } else {
        "Send the file here, not the zip. The deadline has passed, so the host decides whether to add your track."
            .to_string()
    };
    pack_steps(filename, extensions, &send)
}

/// The pack caption for a person a host adds mid-event (MSW-260). The steps
/// are the same as a signup reads; step 3 waits for the track the host gives
/// them, so nothing asks them for a seed.
pub(crate) fn fill_in_pack_caption(filename: &str, extensions: &[String]) -> String {
    pack_steps(
        filename,
        extensions,
        "Send the file here, not the zip, when your track arrives.",
    )
}

/// The pack caption for a person who joined by sending the seed first
/// (D-125). The seed is in, so the third step waits for the next track.
pub(crate) fn pack_after_file_caption(filename: &str, extensions: &[String]) -> String {
    pack_steps(
        filename,
        extensions,
        "Send the file here, not the zip, when the next track arrives.",
    )
}

/// The caption of the pack post in the announcement channel (D-125). It
/// names the file and how to join, and it asks nobody for a seed in public.
pub(crate) fn pack_channel_caption(filename: &str, extensions: &[String]) -> String {
    pack_steps(
        filename,
        extensions,
        "Run /swap join here, then send your track to the bot in a direct message.",
    )
}

/// The pack message that the setup review previews, before a seed deadline
/// exists. The same builder as the delivered pack, so the preview cannot drift.
pub fn pack_preview(filename: &str, extensions: &[String]) -> String {
    pack_steps(
        filename,
        extensions,
        "Send the file here before the deadline, not the zip.",
    )
}

/// The three pack steps. Every pack type reads the same order: get the
/// material, make one or two minutes, export it once and send that file, never
/// the zip. The caller owns the send sentence: a signup sends a seed, a person
/// a host adds waits for a track (MSW-260).
fn pack_steps(filename: &str, extensions: &[String], send: &str) -> String {
    // D-117: one pack message for every pack. The file says what it holds.
    let formats = format_list(extensions);
    let tracker = "Use a tracker such as OpenMPT (free, openmpt.org). A tracker is a music app that edits these files.";
    let length = "Make one or two minutes of music. An unfinished idea is fine.";
    let name_rule = crate::copy::NAME_RULE;
    let zip = pack_extension(filename) == "zip";
    let open = if zip {
        "Unzip it. If it has a module, open that in OpenMPT; if it has samples, start a new track and load them."
    } else {
        "Open the file in OpenMPT and use it as your start."
    };
    // A single-file pack has no zip to warn about.
    let send = if zip {
        send.to_string()
    } else {
        send.replace(", not the zip", "")
    };
    format!(
        "Starter pack {filename}. {tracker}\n1. {open}\n2. {length}\n3. Export it as {formats}. {send} {}\n{name_rule}",
        crate::copy::LINK_TIP
    )
}

pub fn lock_roster(db: &Db, event_id: &str, now: i64) -> Result<LockOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    // D-122: rounds mode closes Round 1; queue mode closes joining.
    let action = if parse_settings(&event)?.mode == crate::settings::Mode::Queue {
        "close joining"
    } else {
        "close Round 1"
    };
    require_state(&event, EventState::Signup, action, "signup")?;
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::Signup {
        return Err(EngineError::WrongEventState {
            action,
            state: current.state,
            expected: "signup",
        });
    }
    let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
    if participants.is_empty() {
        return Err(EngineError::NoParticipants);
    }
    let tracks = TrackRepo::list_for_event(&transaction, event_id)?;
    if tracks.is_empty() {
        return Err(EngineError::NoSeededTracks);
    }
    let pending = LateSeedRepo::list_pending(&transaction, event_id)?.len();
    if pending > 0 {
        return Err(EngineError::LateSeedsPending { count: pending });
    }

    let mut active = 0;
    let mut dropped = Vec::new();
    for mut participant in participants {
        if !matches!(
            participant.membership,
            Membership::SignedUp | Membership::Seeded
        ) {
            continue;
        }
        let has_track = tracks
            .iter()
            .any(|track| track.owner_id == participant.user_id);
        if has_track {
            participant.membership = Membership::Active;
            participant.role = Role::Participant;
            active += 1;
        } else if participant.role == Role::FillIn {
            // A fill-in that the host added keeps the role (MSW-260).
            participant.membership = Membership::Active;
        } else {
            // D-117: a signup with no Round 1 track is dropped when Round 1
            // closes. The row goes: the person held nothing, so no turn, seen
            // pair, or credit names them, and the host can add them again
            // later. They get one DM; the audit keeps the name.
            dropped.push(participant.user_id.clone());
            enqueue_effect(
                &transaction,
                event_id,
                &Effect::Dm {
                    user_id: participant.user_id.clone(),
                    content: crate::copy::dropped_at_lock(
                        parse_settings(&event)?.mode == crate::settings::Mode::Queue,
                    )
                    .to_string(),
                    file_ask: false,
                },
                now,
            )?;
            ParticipantRepo::delete(&transaction, event_id, &participant.user_id)?;
            continue;
        }
        participant.updated_at = now;
        ParticipantRepo::upsert(&transaction, &participant)?;
    }

    if active == 0 {
        return Err(EngineError::NoSeededTracks);
    }
    let settings = parse_settings(&current)?;
    let minimum = settings.seed_min.max(2);
    if (active as u32) < minimum {
        return Err(EngineError::SeedMinimum {
            seeds: active,
            minimum,
        });
    }
    if let Some(round) = RoundRepo::get(&transaction, event_id, 1)?
        && round.status == RoundStatus::Open
    {
        RoundRepo::set_status(&transaction, event_id, 1, RoundStatus::Closed, now)?;
    }
    EventRepo::set_seed_round_closed_at(&transaction, event_id, Some(now))?;
    EventRepo::set_state(&transaction, event_id, EventState::ScheduleReview, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        if settings.mode == Mode::Queue {
            "Seed intake closed and participants fixed"
        } else {
            "Seed round closed and participants fixed"
        },
        None,
        &serde_json::json!({ "active": active, "dropped": dropped }).to_string(),
    )?;
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);
    Ok(LockOutcome {
        active,
        dropped: dropped.len(),
    })
}

pub fn list_availability(db: &Db, event_id: &str) -> Result<Vec<AvailabilityRecord>, EngineError> {
    Ok(AvailabilityRepo::list_for_event(db.conn(), event_id)?)
}

pub fn add_availability(
    db: &Db,
    event_id: &str,
    participant_id: &str,
    starts_at: i64,
    ends_at: i64,
    note: Option<&str>,
    now: i64,
) -> Result<AvailabilityRecord, EngineError> {
    let event = load_event(db, event_id)?;
    // D-125/D-126: after the roster lock the app offers no away dates, and
    // the engine refuses them too. Pause offers is the tool then.
    if !matches!(event.state, EventState::Draft | EventState::Signup) {
        return Err(EngineError::WrongEventState {
            action: "availability",
            state: event.state,
            expected: "draft or signup",
        });
    }
    if starts_at >= ends_at {
        return Err(EngineError::InvalidAvailability);
    }
    let settings = parse_settings(&event)?;
    // R3 M4: the queue reads no away dates. A pause is the queue tool.
    if settings.mode == Mode::Queue {
        return Err(EngineError::AwayInQueue);
    }
    if ParticipantRepo::get(db.conn(), event_id, participant_id)?.is_none() {
        return Err(EngineError::ParticipantNotFound(participant_id.to_string()));
    }
    let id = format!(
        "av{}",
        &swap_files::sha256_hex(
            format!("msw-availability:{event_id}:{participant_id}:{starts_at}:{ends_at}:{now}")
                .as_bytes()
        )[..16]
    );
    let range = AvailabilityRecord {
        id,
        event_id: event_id.to_string(),
        participant_id: participant_id.to_string(),
        starts_at,
        ends_at,
        kind: "away".to_string(),
        note: note.map(str::to_string),
        created_at: now,
    };
    let transaction = begin(db)?;
    AvailabilityRepo::insert(&transaction, &range)?;
    // D-126: away dates exist only before the lock. The start DM names the
    // rounds that the plan leaves out.
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::Dm {
            user_id: participant_id.to_string(),
            content: crate::copy::away_text(starts_at, ends_at),
            file_ask: false,
        },
        now,
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Availability added",
        Some(participant_id),
        &serde_json::json!({
            "startsAt": starts_at,
            "endsAt": ends_at,
            "note": note,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(range)
}

pub fn remove_availability(db: &Db, event_id: &str, id: &str, now: i64) -> Result<(), EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(
        event.state,
        EventState::Draft | EventState::Signup | EventState::ScheduleReview
    ) {
        return Err(EngineError::WrongEventState {
            action: "availability",
            state: event.state,
            expected: "draft, signup, or schedule review",
        });
    }
    let transaction = begin(db)?;
    if !AvailabilityRepo::delete(&transaction, event_id, id)? {
        return Err(EngineError::InvalidAvailability);
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Availability removed",
        Some(id),
        "{}",
    )?;
    commit(transaction)?;
    Ok(())
}

pub fn start_event(db: &Db, event_id: &str, now: i64) -> Result<StartOutcome, EngineError> {
    start_event_inner(db, event_id, None, now, false)
}

/// Lock the schedule and start the event after the host confirmed that the
/// empty cells stay empty (MSW-217). The audit entry names the empty cells.
pub fn start_event_accepting_gaps(
    db: &Db,
    event_id: &str,
    channel_id: Option<&str>,
    now: i64,
) -> Result<StartOutcome, EngineError> {
    start_event_inner(db, event_id, channel_id, now, true)
}

/// Start the event and post the start in the announcement channel. The state change and the outbound message commit together.
pub fn start_event_with_channel(
    db: &Db,
    event_id: &str,
    channel_id: Option<&str>,
    now: i64,
) -> Result<StartOutcome, EngineError> {
    start_event_inner(db, event_id, channel_id, now, false)
}

fn start_event_inner(
    db: &Db,
    event_id: &str,
    channel_id: Option<&str>,
    now: i64,
    accept_gaps: bool,
) -> Result<StartOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "event start",
        "schedule review",
    )?;
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action: "event start",
            state: current.state,
            expected: "schedule review",
        });
    }
    let plan = PlanRepo::latest(&transaction, event_id)?.ok_or(EngineError::NoPlan)?;
    if EventRepo::round_model(&transaction, event_id)? == 1 {
        let seed_round =
            RoundRepo::get(&transaction, event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
        if seed_round.status != RoundStatus::Closed {
            return Err(EngineError::SeedRoundNotOpen);
        }
    }
    let assignments = PlanRepo::list_assignments(&transaction, event_id, plan.version)?;
    let (active, owners, names, departed) = plan_roster(&transaction, event_id)?;
    let settings = parse_settings(&event)?;
    // MSW-107: the untrusted planner proposes; the independent checker decides.
    // MSW-217: empty cells need an explicit host confirmation.
    let levels = settings.levels();
    let lock_input = crate::plan_check::LockInput {
        assignments: &assignments,
        rounds: plan.rounds,
        active: &active,
        owners: &owners,
        names: &names,
        departed: &departed,
        allow_gaps: settings.handoff_policy.as_deref() == Some("Flexible"),
        accept_gaps,
        levels: &levels,
    };
    crate::plan_check::check_before_lock(&lock_input).map_err(EngineError::PlanBlocked)?;
    let accepted_holes = if accept_gaps {
        crate::plan_check::find_holes(&lock_input)
    } else {
        Vec::new()
    };
    validate_plan_assignments(
        &assignments,
        plan.rounds,
        &active,
        &owners,
        &departed,
        settings.handoff_policy.as_deref() == Some("Flexible") || accept_gaps,
    )?;
    let mut cursor = now;
    for index in 0..plan.rounds {
        let final_round = index + 1 == plan.rounds;
        cursor += if final_round {
            settings.final_round_secs()
        } else {
            settings.round_window_secs
        };
        let round_no = index + 2;
        if RoundRepo::get(&transaction, event_id, round_no)?.is_none() {
            RoundRepo::insert(
                &transaction,
                &EventRoundRecord {
                    event_id: event_id.to_string(),
                    round_no,
                    kind: RoundKind::Exchange,
                    status: RoundStatus::Planned,
                    opened_at: None,
                    closed_at: None,
                    deadline_at: Some(cursor),
                    original_deadline_at: Some(cursor),
                    final_round,
                    deadline_moves: 0,
                },
            )?;
        }
    }
    EventRepo::set_reveal_at(&transaction, event_id, Some(cursor))?;
    // D-117, R3 M4: a person with away dates learns the rounds in which the
    // plan gives them no turn.
    let away: std::collections::BTreeSet<String> =
        AvailabilityRepo::list_for_event(&transaction, event_id)?
            .into_iter()
            .map(|range| range.participant_id)
            .collect();
    for person in away.iter().filter(|person| active.contains(*person)) {
        let rounds: Vec<u32> = (0..plan.rounds)
            .filter(|round| {
                !assignments.iter().any(|cell| {
                    cell.round == *round && cell.participant_id.as_str() == person.as_str()
                })
            })
            .map(|round| round + 2)
            .collect();
        enqueue_effect(
            &transaction,
            event_id,
            &Effect::Dm {
                user_id: person.clone(),
                content: crate::copy::away_rounds(&rounds),
                file_ask: false,
            },
            now,
        )?;
    }
    let next = current.state.transition_to(EventState::Active)?;
    EventRepo::set_state(&transaction, event_id, next, now)?;
    let effect = channel_id
        .filter(|channel_id| !channel_id.trim().is_empty())
        .map(|channel_id| Effect::Channel {
            channel_id: channel_id.to_string(),
            content: format!(
                "{} is ready. The schedule is locked and the next round opens next. Tracks to edit then arrive in your DMs.",
                event.name
            ),
        });
    if let Some(effect) = &effect {
        enqueue_effect(&transaction, event_id, effect, now)?;
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Event started",
        Some(&format!("Plan v{}", plan.version)),
        &serde_json::json!({
            "announced": effect.is_some(),
            "acceptedHoles": accepted_holes
                .iter()
                .map(|hole| format!("R{:02} {}", hole.round_no, hole.track_code))
                .collect::<Vec<_>>(),
        })
        .to_string(),
    )?;
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, channel_id, now);
    Ok(StartOutcome {
        plan_version: plan.version,
        effects: effect.into_iter().collect(),
    })
}

/// Open the queue. The start freezes the claim and edit windows
/// (D-033) and sends the first wave, so no participant waits for the daily
/// release.
pub fn start_queue_event(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<QueueWaveOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "queue event start",
        "schedule review",
    )?;
    if parse_settings(&event)?.mode != Mode::Queue {
        return Err(EngineError::NotQueueMode);
    }
    let settings = parse_settings(&event)?;
    // D-122: no expected-tracks number. The queue starts with the tracks
    // that arrived. A track whose owner left still goes round (D-051). Only
    // an active participant with no track blocks the start, and the error
    // names the way out.
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let all_tracks = TrackRepo::list_for_event(db.conn(), event_id)?;
    let tracks = all_tracks.len();
    let missing: Vec<String> = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && !all_tracks
                    .iter()
                    .any(|track| track.owner_id == participant.user_id)
        })
        .map(|participant| participant.display_name.clone())
        .collect();
    if !missing.is_empty() {
        return Err(EngineError::QueueTargetMismatch { missing });
    }
    if let Some(claims) = settings.queue_claims_per_participant
        && claims as usize >= tracks
    {
        return Err(EngineError::QueueClaimTarget { claims, tracks });
    }
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action: "queue event start",
            state: current.state,
            expected: "schedule review",
        });
    }
    EventRepo::set_state(&transaction, event_id, EventState::Active, now)?;
    MetaRepo::remove(&transaction, &queue_release_stop_key(event_id))?;
    let wave = dispatch_queue_wave_in(&transaction, event_id, now, "Host")?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Event started",
        None,
        &serde_json::json!({ "mode": "async", "offers": wave.offers }).to_string(),
    )?;
    commit(transaction)?;
    Ok(wave)
}

/// What one stop of the queue did (D-125). The host shows the counts on
/// Mission control and on the blocked reveal card.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueueStopOutcome {
    /// Turns that stay open after the stop; their people were told.
    pub open_turns: usize,
    /// Tracks that never reached the end of the queue.
    pub tracks_out: usize,
    /// Final editors that got a title ask.
    pub titles_asked: usize,
    /// The deadline of the title round.
    pub title_due_at: Option<i64>,
    /// True when the queue was already stopped; nothing changed.
    pub already_stopped: bool,
    pub effects: Vec<Effect>,
}

/// Stop the queue. The host keeps the event state, but the queue sends
/// no further offers until a new start. Open offers and claimed turns finish
/// (D-033). D-125: the stop tells the people with open turns, starts the short
/// title round, and reports what it stopped. D-126: a paused queue can stop.
pub fn stop_queue_event(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<QueueStopOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(event.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "queue stop",
            state: event.state,
            expected: "active or paused",
        });
    }
    if parse_settings(&event)?.mode != Mode::Queue {
        return Err(EngineError::NotQueueMode);
    }
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if !matches!(current.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "queue stop",
            state: current.state,
            expected: "active or paused",
        });
    }
    let open = AssignmentRepo::list_active(&transaction, event_id)?;
    let tracks_out = queue_tracks_out_in(&transaction, event_id)?.len();
    // A second stop changes nothing and sends no second message.
    if MetaRepo::get(&transaction, &queue_release_stop_key(event_id))?.is_some() {
        commit(transaction)?;
        return Ok(QueueStopOutcome {
            open_turns: open.len(),
            tracks_out,
            already_stopped: true,
            title_due_at: super::titles::queue_title_deadline(db, event_id)?,
            ..QueueStopOutcome::default()
        });
    }
    MetaRepo::set(&transaction, &queue_release_stop_key(event_id), "1")?;
    // D-126/R9-3: a seed-only signup was never a queue. A stop there would
    // mark it done and publish an album with no turns.
    if !super::queue::queue_started_in(&transaction, event_id)? {
        return Err(EngineError::QueueNotStarted);
    }
    // D-126: a paused stop names no absolute deadline, because the resume
    // moves the stored one by a length that this call does not know.
    let clock = super::deadline_clock(&transaction, event_id, now)?;
    let shift = (now - clock).max(0);
    let paused = current.state == EventState::Paused;
    let mut effects = Vec::new();
    for assignment in &open {
        let turn = crate::copy::turn_name(&transaction, assignment);
        // R7 host M2: a claimed turn shows its edit deadline, not the old
        // claim deadline that the claim left in the row.
        let deadline = match assignment.status {
            AssignmentStatus::Offered => assignment.claim_deadline_at.or(assignment.due_at),
            _ => assignment.due_at.or(assignment.claim_deadline_at),
        }
        .unwrap_or(now);
        let effect = Effect::Dm {
            user_id: assignment.participant_id.clone(),
            content: crate::copy::queue_stopped_turn(
                turn,
                assignment.status,
                (!paused).then_some(deadline + shift),
                deadline <= clock,
            ),
            // A claimed or overdue turn still asks for the file. An offer
            // asks for a claim, not a file.
            file_ask: !matches!(assignment.status, AssignmentStatus::Offered),
        };
        enqueue_effect(&transaction, event_id, &effect, now)?;
        effects.push(effect);
    }
    // D-125: each track's final editor is asked to name it with a short
    // deadline before Publish.
    let title_effects = start_queue_title_round_in(&transaction, event_id, now)?;
    let title_due_at = super::titles::queue_title_deadline_in(&transaction, event_id)?;
    effects.extend(title_effects.iter().cloned());
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Async queue stopped",
        None,
        &serde_json::json!({
            "openTurns": open.len(),
            "tracksOut": tracks_out,
            "titlesAsked": title_effects.len(),
            "titleDueAt": title_due_at,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);
    Ok(QueueStopOutcome {
        open_turns: open.len(),
        tracks_out,
        titles_asked: title_effects.len(),
        title_due_at,
        already_stopped: false,
        effects,
    })
}

#[cfg(test)]
mod random_tests {
    use super::*;

    use crate::engine::{
        EngineError, JoinRequest, generate_schedule, join_with_seed, open_round, open_seed_round,
        skip,
    };
    use crate::ids::fail_next_random;
    use crate::prepare::PassthroughPreparer;
    use crate::settings::EventSettings;
    use swap_db::{Db, EventRepo, FillInChainRepo, PlanRepo};
    use swap_files::BlobStore;

    fn seed(db: &Db, store: &BlobStore, index: u8, now: i64) {
        let user = format!("user-{index}");
        let mut bytes = b"IMPM".to_vec();
        bytes.push(index);
        bytes.resize(64, index);
        join_with_seed(
            db,
            store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: "evt-1",
                user_id: &user,
                display_name: &user,
                timezone: "Europe/Stockholm",
                max_handoffs: 5,
                filename: "seed.it",
                bytes: &bytes,
            },
            now,
        )
        .unwrap();
    }

    /// An event with five seeds, a locked roster, and a committed plan of two
    /// rounds. The event is in schedule review and no round is open.
    fn scheduled_event(db: &Db, store: &BlobStore) {
        let settings = EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        };
        create_event_with_secret(
            db,
            "evt-1",
            "Test Swap",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        open_seed_round(db, "evt-1", 2_000, None, 1_000).unwrap();
        seed(db, store, 1, 1_100);
        seed(db, store, 2, 1_100);
        seed(db, store, 3, 1_100);
        seed(db, store, 4, 1_100);
        seed(db, store, 5, 1_100);
        lock_roster(db, "evt-1", 1_500).unwrap();
        generate_schedule(db, "evt-1", 1_600).unwrap();
    }

    #[test]
    fn event_creation_fails_when_the_os_random_source_fails() {
        let db = Db::open_in_memory().unwrap();
        fail_next_random();
        let result = create_event(
            &db,
            "evt-1",
            "Test Swap",
            42,
            &EventSettings::default(),
            1_000,
        );
        assert!(matches!(result, Err(EngineError::Random(_))));
        assert!(EventRepo::get(db.conn(), "evt-1").unwrap().is_none());
    }

    #[test]
    fn fill_in_list_start_fails_when_the_os_random_source_fails() {
        use crate::fill_in_chain::start_fill_in_list;

        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        scheduled_event(&db, &store);
        let plan = PlanRepo::latest(db.conn(), "evt-1").unwrap().unwrap();
        let assignments = PlanRepo::list_assignments(db.conn(), "evt-1", plan.version).unwrap();
        let target = assignments
            .iter()
            .find(|row| row.round == 0)
            .cloned()
            .unwrap();
        let incoming = assignments
            .iter()
            .find(|row| row.round == 0 && row.track_code != target.track_code)
            .unwrap();
        start_event(&db, "evt-1", 1_700).unwrap();
        open_round(&db, "evt-1", 0, 2_000).unwrap();
        skip(&db, "evt-1", &target.participant_id, 2_100).unwrap();
        fail_next_random();
        let result = start_fill_in_list(
            &db,
            "evt-1",
            &target.track_code,
            2,
            std::slice::from_ref(&incoming.participant_id),
            2_200,
        );
        assert!(matches!(result, Err(EngineError::Random(_))));
        assert!(
            FillInChainRepo::list_for_event(db.conn(), "evt-1")
                .unwrap()
                .is_empty(),
            "the failed chain leaves no row"
        );
    }
}

#[cfg(test)]
mod pack_caption_tests {
    use super::pack_caption;

    fn extensions(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    // scenario: The pack message tells a person to keep their name out of the file
    #[test]
    fn every_pack_message_ends_with_the_name_rule() {
        for filename in ["pack.zip", "template.it", "reference.mp3"] {
            let ask = pack_caption(filename, 2_000, 1_000, &extensions(&["it"]));
            let fill_in = super::fill_in_pack_caption(filename, &extensions(&["it"]));
            for text in [ask, fill_in] {
                assert!(
                    text.ends_with(
                        "\nDo not write your name in the file. The next person can read the names inside it."
                    ),
                    "{filename}: {text}"
                );
            }
        }
    }

    #[test]
    fn a_zip_pack_tells_a_first_timer_the_three_steps() {
        let text = pack_caption(
            "pack.zip",
            1_764_412_800,
            1_764_400_000,
            &extensions(&["it", "xm"]),
        );
        assert!(text.starts_with("Starter pack pack.zip."), "{text}");
        assert!(
            text.contains("Use a tracker such as OpenMPT (free, openmpt.org)."),
            "{text}"
        );
        assert!(text.contains("OpenMPT (free, openmpt.org)."), "{text}");
        assert!(
            text.contains(
                "1. Unzip it. If it has a module, open that in OpenMPT; if it has samples, start a new track and load them."
            ),
            "{text}"
        );
        assert!(
            text.contains("2. Make one or two minutes of music. An unfinished idea is fine."),
            "{text}"
        );
        assert!(
            text.contains(
                "3. Export it as .it or .xm. Send the file here before <t:1764412800:f>, not the zip."
            ),
            "{text}"
        );
        assert_eq!(text.matches("<t:").count(), 1, "{text}");
        // Three steps and the name rule: four lines after the lead.
        assert_eq!(text.matches("\n").count(), 4, "{text}");
    }

    #[test]
    fn a_single_file_pack_is_opened_and_names_no_zip() {
        let text = pack_caption(
            "template.it",
            1_764_412_800,
            1_764_400_000,
            &extensions(&["it"]),
        );
        assert!(
            text.contains("1. Open the file in OpenMPT and use it as your start."),
            "{text}"
        );
        assert!(
            text.contains("3. Export it as .it. Send the file here before <t:1764412800:f>."),
            "{text}"
        );
        assert!(!text.contains("zip"), "{text}");
    }

    #[test]
    fn a_passed_seed_deadline_keeps_the_steps_and_names_the_host() {
        let text = pack_caption("pack.zip", 1_000, 2_000, &extensions(&["it"]));
        assert!(!text.contains("<t:"), "{text}");
        assert!(
            text.contains("3. Export it as .it. Send the file here, not the zip. The deadline has passed, so the host decides whether to add your track."),
            "{text}"
        );
    }
}
