//! The reveal: album delivery, reveal messages, the package, and the ZIP.

use swap_core::{AssignmentStatus, EventState, Membership, Role, album_order};
use swap_db::{
    AlbumArtRepo, AssignmentRepo, AuditRepo, Db, EventRepo, FileRepo, HiddenCreditRepo,
    HostDecisionRepo, LateSeedRepo, ParticipantRecord, ParticipantRepo, PlanRepo, RoundRepo,
    TrackCommentRepo, TrackRepo, TrackTitleRepo,
};
use swap_files::BlobStore;

use super::{
    EngineError, HOST_COMMENT_AUTHOR, begin_transition, commit, load_event, parse_settings,
    pass_stranded_round, queue_done_in, queue_tracks_out_in,
};
use crate::delivery::{cancel_pending_title_asks, enqueue_effect};
use crate::effects::Effect;
use crate::settings::Mode;
use crate::status_post;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditEntry {
    pub round: u32,
    pub participant_id: String,
    pub display_name: String,
    pub status: AssignmentStatus,
    pub fill_in: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackCredits {
    pub track_code: String,
    pub title: Option<String>,
    pub seed_owner: String,
    pub seed_owner_name: String,
    pub entries: Vec<CreditEntry>,
    pub comments: Vec<RevealComment>,
    /// The accounts whose version a rewind kept as extra material (D-053).
    /// The public post marks that pass as a B-side (MSW-282).
    pub bside_holders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealOutcome {
    pub tracks: Vec<TrackCredits>,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealPackage {
    pub event_name: String,
    pub event_state: EventState,
    pub published: bool,
    pub album: Vec<RevealTrack>,
    /// The exact channel messages that the reveal sends, in order.
    pub posts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealTrack {
    pub position: u32,
    pub track_code: String,
    pub title: Option<String>,
    pub seed_owner_id: String,
    pub seed_owner_name: String,
    pub credits: Vec<CreditEntry>,
    pub comments: Vec<RevealComment>,
    pub versions: Vec<RevealVersion>,
    pub stats: RevealStats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealComment {
    pub id: String,
    pub participant_id: String,
    pub author_name: String,
    pub kind: String,
    pub body: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealVersion {
    pub version: u32,
    pub holder_id: String,
    pub holder_name: String,
    pub role: RevealVersionRole,
    pub round: Option<u32>,
    pub file_id: String,
    pub extension: String,
    pub created_at: i64,
    pub playable: bool,
    pub final_version: bool,
    /// True for a version that a rewind replaced. The reveal keeps it as
    /// credited extra material (a B-side).
    pub extra_material: bool,
    /// True when the host imported this version with an explicit override
    /// (MSW-118). The credit still belongs to the participant.
    pub imported_by_host: bool,
    /// What this version holds and what its editor changed (D-102). It is
    /// host-only until the reveal (D-100).
    pub summary: Option<crate::round_summary::ChangeSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevealVersionRole {
    Seed,
    Edit,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RevealStats {
    pub edits: u32,
    pub fill_ins: u32,
    pub skips: u32,
    pub contributors: u32,
}

pub fn reveal(db: &Db, event_id: &str, now: i64) -> Result<RevealOutcome, EngineError> {
    reveal_with_channel(db, event_id, None, now)
}

/// How the reveal delivers the album (D-106).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlbumDelivery {
    /// The ZIP fits the channel's upload limit, so the reveal attaches it.
    Attached,
    /// The ZIP is too large, so the reveal posts the host's link.
    Linked(String),
}

/// The words for one album delivery. The channel post and the reveal DM both
/// read this one builder, so their texts cannot drift (D-106).
#[derive(Debug, Clone, PartialEq, Eq)]
struct AlbumWords {
    /// The sentence that the reveal channel carries.
    post: String,
    /// The sentence that each reveal DM carries.
    dm: String,
}

impl AlbumDelivery {
    fn words(&self) -> AlbumWords {
        match self {
            Self::Attached => AlbumWords {
                post: "The album is attached to this post.".to_string(),
                dm: "The album is in the reveal channel.".to_string(),
            },
            Self::Linked(url) => AlbumWords {
                post: format!("The album is at {url}"),
                dm: format!("The album is at {url}"),
            },
        }
    }
}

/// The album that the host hands to the reveal: the ready ZIP, the channel
/// upload limit that the adapter reports, and the link that the host supplied
/// when the ZIP is too large (D-106).
struct RevealAlbum {
    zip: Vec<u8>,
    upload_limit: u64,
    url: Option<String>,
}

impl RevealAlbum {
    /// Attach the album when it fits, post the host's link when it does not,
    /// and refuse when it is too large and the host gave no link.
    fn delivery(&self) -> Result<AlbumDelivery, EngineError> {
        let bytes = self.zip.len() as u64;
        if bytes <= self.upload_limit {
            return Ok(AlbumDelivery::Attached);
        }
        match self.url.as_deref().map(album_link) {
            Some(Ok(url)) => Ok(AlbumDelivery::Linked(url)),
            Some(Err(error)) => Err(error),
            None => Err(EngineError::AlbumTooLarge {
                bytes,
                limit: self.upload_limit,
            }),
        }
    }
}

/// An album link is one http or https address with no spaces (D-106).
fn album_link(value: &str) -> Result<String, EngineError> {
    let url = value.trim();
    let lower = url.to_ascii_lowercase();
    let safe = !url.is_empty()
        && url.len() <= 500
        && url
            .chars()
            .all(|character| !character.is_whitespace() && !character.is_control());
    if safe && (lower.starts_with("http://") || lower.starts_with("https://")) {
        Ok(url.to_string())
    } else {
        Err(EngineError::AlbumLinkInvalid)
    }
}

pub fn reveal_with_channel(
    db: &Db,
    event_id: &str,
    reveal_channel_id: Option<&str>,
    now: i64,
) -> Result<RevealOutcome, EngineError> {
    reveal_with_album(db, event_id, reveal_channel_id, None, None, now)
}

/// The reveal that delivers the album (D-106). The host passes the ready ZIP,
/// the upload limit that the transport adapter reports, and the link that the
/// host supplied for an album that is too large to attach.
pub fn reveal_delivering(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    reveal_channel_id: &str,
    upload_limit: u64,
    album_url: Option<&str>,
    now: i64,
) -> Result<RevealOutcome, EngineError> {
    let zip = reveal_zip(db, store, event_id)?;
    let album = RevealAlbum {
        zip,
        upload_limit,
        url: album_url.map(str::to_string),
    };
    let art = AlbumArtRepo::get(db.conn(), event_id)?.and_then(|art| {
        store
            .read(&art.sha256)
            .ok()
            .map(|bytes| (art.extension.clone(), bytes))
    });
    reveal_with_album(db, event_id, Some(reveal_channel_id), Some(album), art, now)
}

fn reveal_with_album(
    db: &Db,
    event_id: &str,
    reveal_channel_id: Option<&str>,
    album: Option<RevealAlbum>,
    art: Option<(String, Vec<u8>)>,
    now: i64,
) -> Result<RevealOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    match event.state {
        EventState::Active | EventState::Paused => {}
        _ => {
            return Err(EngineError::WrongEventState {
                action: "reveal",
                state: event.state,
                expected: "active or paused",
            });
        }
    }
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if !matches!(current.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "reveal",
            state: current.state,
            expected: "active or paused",
        });
    }
    let active = AssignmentRepo::list_active(&transaction, event_id)?;
    if !active.is_empty() {
        return Err(EngineError::PendingAssignments {
            count: active.len(),
            ids: active.into_iter().map(|assignment| assignment.id).collect(),
        });
    }
    // MSW-213: the reveal names the exact turn that still needs a resolution
    // instead of a generic "resolve it in mission control". A turn that no
    // person can take is stranded, and the reveal passes it unchanged
    // (MSW-253).
    let settings = parse_settings(&current)?;
    // D-124: a queue reveal waits until every track is finished or the host
    // stopped the queue. The page names the tracks that are still out.
    if settings.mode == Mode::Queue && !queue_done_in(&transaction, event_id, current.state, now)? {
        return Err(EngineError::QueueNotDone {
            tracks: queue_tracks_out_in(&transaction, event_id)?,
        });
    }
    if let Some(plan) = PlanRepo::latest(&transaction, event_id)? {
        for round in 0..plan.rounds {
            pass_stranded_round(&transaction, event_id, round, now)?;
        }
    }
    let pending = LateSeedRepo::list_pending(&transaction, event_id)?.len();
    if pending > 0 {
        return Err(EngineError::LateSeedsPending { count: pending });
    }
    let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
    let assignments = AssignmentRepo::list_for_event(&transaction, event_id)?;
    if let Some(plan) = PlanRepo::latest(&transaction, event_id)? {
        for round in 0..plan.rounds {
            let opened = RoundRepo::get(&transaction, event_id, round + 2)?
                .is_some_and(|row| row.opened_at.is_some());
            if !opened
                && !assignments
                    .iter()
                    .any(|assignment| assignment.round == round)
            {
                return Err(EngineError::PlanNotFinished { round });
            }
        }
    }
    // D-110/D-129: the public reveal never names a removed or hidden person.
    let hidden = HiddenCreditRepo::list_for_event(&transaction, event_id)?;
    let participant_name = |user_id: &str| public_credit_name(&participants, &hidden, user_id);
    let comment_name = |user_id: &str| public_comment_author(&participants, &hidden, user_id);
    let titles = TrackTitleRepo::list_for_event(&transaction, event_id)?;
    let all_comments = TrackCommentRepo::list_for_event(&transaction, event_id)?;
    let mode = settings.mode;
    let mut tracks = Vec::new();
    for track in TrackRepo::list_for_event(&transaction, event_id)? {
        let entries = assignments
            .iter()
            .filter(|assignment| assignment.track_code == track.code)
            .filter(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Submitted
                        | AssignmentStatus::SkippedAfterClaim
                        | AssignmentStatus::SkippedBeforeClaim
                )
            })
            .map(|assignment| CreditEntry {
                round: assignment.round,
                participant_id: assignment.participant_id.clone(),
                display_name: participant_name(&assignment.participant_id),
                status: assignment.status,
                fill_in: crate::fill_in::is_fill_in_turn(event_id, assignment)
                    || participants
                        .iter()
                        .find(|participant| participant.user_id == assignment.participant_id)
                        .is_some_and(|participant| participant.role == Role::FillIn),
            })
            .collect();
        // D-053: a rewind keeps the discarded version as credited extra
        // material. The public post marks that pass as a B-side (MSW-282).
        let bside_holders = FileRepo::list_live_for_track(&transaction, event_id, &track.code)?
            .into_iter()
            .filter(|file| file.extra_material)
            .map(|file| file.holder_id)
            .collect();
        tracks.push(TrackCredits {
            title: titles
                .iter()
                .find(|title| title.track_code == track.code)
                .map(|title| title.title.clone()),
            comments: all_comments
                .iter()
                .filter(|comment| comment.track_code == track.code && comment.redacted_at.is_none())
                .map(|comment| RevealComment {
                    id: comment.id.clone(),
                    participant_id: comment.participant_id.clone(),
                    author_name: comment_name(&comment.participant_id),
                    kind: comment.kind.clone(),
                    body: comment.body.clone(),
                    created_at: comment.created_at,
                })
                .collect(),
            track_code: track.code,
            seed_owner_name: participant_name(&track.owner_id),
            seed_owner: track.owner_id,
            entries,
            bside_holders,
        });
    }
    let order = album_order(
        &tracks
            .iter()
            .map(|track| track.track_code.clone())
            .collect::<Vec<_>>(),
        event.seed,
    );
    tracks.sort_by_key(|track| {
        order
            .iter()
            .position(|code| code == &track.track_code)
            .unwrap_or(usize::MAX)
    });
    // The reveal transition mints the capability that turns host-only
    // identity into participant text (MSW-105).
    let next = current.state.transition_to(EventState::Reveal)?;
    let revealed = swap_core::Revealed::of(next).ok_or_else(|| EngineError::WrongEventState {
        action: "reveal",
        state: current.state,
        expected: "active or paused",
    })?;
    // D-106: the album is attached when its ZIP fits the server limit. A ZIP
    // that does not fit needs the host's link, and no link refuses the reveal.
    let album = album
        .map(|album| {
            let delivery = album.delivery()?;
            Ok::<_, EngineError>((album.zip, delivery))
        })
        .transpose()?;
    let words = album.as_ref().map(|(_, delivery)| delivery.words());
    let channel_note = match album.as_ref() {
        Some((_, AlbumDelivery::Linked(_))) => words.as_ref().map(|words| words.post.as_str()),
        _ => None,
    };
    let dm_note = words.as_ref().map(|words| words.dm.as_str());
    let effects = reveal_channel_id
        .filter(|channel_id| !channel_id.trim().is_empty())
        .map(|channel_id| {
            let mut effects = Vec::new();
            // D-137: the album art is its own image message before the album.
            if let Some((extension, bytes)) = &art {
                effects.push(Effect::ChannelFile {
                    channel_id: channel_id.to_string(),
                    filename: format!("album-art.{extension}"),
                    bytes: bytes.clone(),
                    content: "Album art.".to_string(),
                });
            }
            // The album post comes first, so the DM's "attached above" is true
            // for a reader in the channel.
            if let Some((zip, AlbumDelivery::Attached)) = &album {
                effects.push(Effect::ChannelFile {
                    channel_id: channel_id.to_string(),
                    filename: "album.zip".to_string(),
                    bytes: zip.clone(),
                    content: words
                        .as_ref()
                        .map(|words| words.post.clone())
                        .unwrap_or_default(),
                });
            }
            effects.extend(
                reveal_messages(&event.name, &tracks, mode, channel_note)
                    .into_iter()
                    .map(|content| Effect::Channel {
                        channel_id: channel_id.to_string(),
                        content,
                    }),
            );
            for participant in &participants {
                // D-107: a person who left still gets the reveal DM, because
                // they are credited in the album. Only a removal ends it.
                if participant.membership == Membership::Removed {
                    continue;
                }
                let dm = swap_core::RevealDmText::at_reveal(
                    swap_core::HostOnly::new(reveal_dm_content(
                        &event.name,
                        channel_id,
                        &tracks,
                        &participant.user_id,
                        dm_note,
                    )),
                    &revealed,
                );
                effects.push(Effect::RevealDm {
                    user_id: participant.user_id.clone(),
                    event_id: event_id.to_string(),
                    content: dm.content.clone(),
                });
            }
            effects
        })
        .unwrap_or_default();
    for decision in HostDecisionRepo::list_open(&transaction, event_id)? {
        // The reveal ends every phase: a card from an older round is stale.
        let track_code = decision
            .assignment_id
            .as_deref()
            .and_then(|id| AssignmentRepo::get(&transaction, id).ok().flatten())
            .map(|assignment| assignment.track_code);
        HostDecisionRepo::close(
            &transaction,
            &decision.id,
            "addressed",
            now,
            "the event revealed; the card is from an earlier phase",
        )?;
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Host",
            "Earlier-phase card closed",
            track_code.as_deref(),
            &serde_json::json!({
                "reason": "This card is from an earlier phase. The reveal closed it.",
                "kind": decision.kind,
                "assignmentId": decision.assignment_id,
            })
            .to_string(),
        )?;
    }
    // D-128: the reveal ends every open round. A round that stays open would
    // keep the event from deletion and show a deadline after the album.
    RoundRepo::close_open_rounds(&transaction, event_id, now)?;
    EventRepo::set_state(&transaction, event_id, next, now)?;
    // R13: the reveal ends every title. Cancel a queued title ask so nobody
    // gets a dead "Name the track" button after the album is out.
    cancel_pending_title_asks(&transaction, event_id, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Event revealed",
        None,
        &serde_json::json!({ "tracks": tracks.len() }).to_string(),
    )?;
    for (index, effect) in effects.iter().enumerate() {
        // Keep split reveal messages in order. The id remains stable per chunk.
        enqueue_effect(&transaction, event_id, effect, now + index as i64)?;
    }
    commit(transaction)?;
    if let Some(channel_id) = reveal_channel_id.filter(|channel| !channel.trim().is_empty()) {
        status_post::record_reveal_channel(db.conn(), event_id, channel_id)?;
    }
    status_post::refresh_quietly(db, event_id, reveal_channel_id, now);
    Ok(RevealOutcome { tracks, effects })
}

/// D-110/D-129: the name that the public reveal uses for one person. A
/// person whose credit the host hid, and a person who is no longer in the
/// roster, read as `Removed participant`. A removed person whose credit the
/// host kept, and a person who left, keep their name (D-107, D-110).
fn public_credit_name(
    participants: &[ParticipantRecord],
    hidden: &[String],
    user_id: &str,
) -> String {
    if hidden.iter().any(|hidden| hidden == user_id) {
        return crate::blocks::HIDDEN_CREDIT_NAME.to_string();
    }
    // D-110: a removal alone does not hide the credit. The host chose at the
    // ban, and that choice is the hidden-credit row.
    participants
        .iter()
        .find(|participant| participant.user_id == user_id)
        .map(|participant| participant.display_name.clone())
        .unwrap_or_else(|| crate::blocks::HIDDEN_CREDIT_NAME.to_string())
}

/// D-129: the public comment author. A removed or hidden person reads as
/// "a removed participant"; the host's own note still reads "Host".
fn public_comment_author(
    participants: &[ParticipantRecord],
    hidden: &[String],
    user_id: &str,
) -> String {
    if user_id == HOST_COMMENT_AUTHOR {
        return "Host".to_string();
    }
    let removed = hidden.iter().any(|hidden| hidden == user_id)
        || participants
            .iter()
            .find(|participant| participant.user_id == user_id)
            .is_none_or(|participant| participant.membership == Membership::Removed);
    if removed {
        "a removed participant".to_string()
    } else {
        participants
            .iter()
            .find(|participant| participant.user_id == user_id)
            .map(|participant| participant.display_name.clone())
            .unwrap_or_else(|| "a removed participant".to_string())
    }
}

/// The closing line of the reveal post and the reveal DM.
pub const THANK_YOU: &str = "Thank you for making something none of us could have made alone.";

fn reveal_messages(
    event_name: &str,
    tracks: &[TrackCredits],
    mode: Mode,
    album_note: Option<&str>,
) -> Vec<String> {
    const LIMIT: usize = 1_800;
    let event_name = safe_reveal_text(event_name);
    let mut messages = Vec::new();
    let mut current = format!("{event_name} — reveal");
    for (index, track) in tracks.iter().enumerate() {
        // MSW-282: one pass per turn, in round order, with its round label.
        // A rewind pass is marked as a B-side.
        let editors = {
            let mut submitted = track
                .entries
                .iter()
                .filter(|entry| entry.status == AssignmentStatus::Submitted)
                .collect::<Vec<_>>();
            submitted.sort_by_key(|entry| entry.round);
            let names = submitted
                .iter()
                .map(|entry| {
                    let name = safe_reveal_text(&entry.display_name);
                    let mut pass = match pass_label(mode, entry.round) {
                        Some(label) => format!("{label} {name}"),
                        None => name,
                    };
                    if entry.fill_in {
                        pass.push_str(" (stepped in)");
                    }
                    if track.bside_holders.contains(&entry.participant_id) {
                        pass.push_str(" (B-side)");
                    }
                    pass
                })
                .collect::<Vec<_>>();
            if names.is_empty() {
                String::new()
            } else {
                format!(" · edited by {}", names.join(" · "))
            }
        };
        // D-113, D-122: an untitled track is "<owner>'s track", never a code.
        let title = track
            .title
            .as_deref()
            .map(safe_reveal_text)
            .unwrap_or_else(|| {
                if track.seed_owner_name == crate::blocks::HIDDEN_CREDIT_NAME {
                    // D-141: the position keeps two untitled tracks apart.
                    format!("Untitled track {}", index + 1)
                } else {
                    format!(
                        "Untitled · {}",
                        crate::copy::possessive_track(&safe_reveal_text(&track.seed_owner_name))
                    )
                }
            });
        let skipped = track
            .entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.status,
                    AssignmentStatus::SkippedBeforeClaim | AssignmentStatus::SkippedAfterClaim
                )
            })
            .collect::<Vec<_>>();
        // D-118: skips show as an anonymous count, never with names.
        let skip_text = match skipped.len() {
            0 => String::new(),
            1 => " · 1 skipped turn".to_string(),
            count => format!(" · {count} skipped turns"),
        };
        let mut line = format!(
            "\n**{}**\nStarted by {}{}{}",
            title,
            if track.seed_owner_name == crate::blocks::HIDDEN_CREDIT_NAME {
                "a removed participant".to_string()
            } else {
                safe_reveal_text(&track.seed_owner_name)
            },
            editors,
            skip_text,
        );
        for comment in &track.comments {
            line.push_str(&format!(
                "\n  {}: {}",
                safe_reveal_text(&comment.author_name),
                safe_reveal_text(&comment.body)
            ));
        }
        if current.chars().count() + line.chars().count() > LIMIT {
            messages.push(current);
            current = format!("{event_name} — reveal (continued)");
        }
        current.push_str(&line);
    }
    messages.push(current);
    // D-106: an album that the reveal links instead of attaches states where
    // it is, in the words of the one album builder.
    if let Some(note) = album_note {
        let last = messages.len() - 1;
        messages[last].push_str("\n\n");
        messages[last].push_str(note);
    }
    if let Some(last) = messages.last_mut() {
        last.push_str("\n\n");
        last.push_str(THANK_YOU);
    }
    let mut bounded = Vec::new();
    for message in messages {
        let chars: Vec<char> = message.chars().collect();
        if chars.len() <= 1_900 {
            bounded.push(message);
        } else {
            for chunk in chars.chunks(1_900) {
                bounded.push(chunk.iter().collect());
            }
        }
    }
    bounded
}

/// The label of one pass in the public reveal post (MSW-282). Classic rounds
/// start at R2 because R1 is the first round. The queue has no label: a
/// participant never saw a batch, and the editors are in order (idea 4).
fn pass_label(mode: Mode, round: u32) -> Option<String> {
    match mode {
        Mode::Classic => Some(format!("R{}", round + 2)),
        Mode::Queue => None,
    }
}

/// D-113/D-141: a track's title, or the owner's track. A hidden owner is no
/// name, so the track reads "Untitled track".
fn album_track_label(title: Option<&str>, seed_owner_name: &str) -> String {
    match title {
        Some(title) => title.to_string(),
        None if seed_owner_name == crate::blocks::HIDDEN_CREDIT_NAME => {
            "Untitled track".to_string()
        }
        None => crate::copy::possessive_track(seed_owner_name),
    }
}

fn safe_reveal_text(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .replace("@everyone", "@ everyone")
        .replace("@here", "@ here")
        .replace("<@", "< @")
        .replace("<#", "< #")
}

/// The reveal DM to one participant (MSW-224, D-113). It shows the full path
/// of every track the person touched, their seed included, in order:
/// `**Title**: Mira (seed) → Ola → you → Kim`. Titles name the tracks after the
/// reveal; an untitled track is named by its seed owner. It never shows a
/// code, says where the album is, and stays in one Discord message.
fn reveal_dm_content(
    event_name: &str,
    reveal_channel_id: &str,
    tracks: &[TrackCredits],
    user_id: &str,
    album_note: Option<&str>,
) -> String {
    const LIMIT: usize = 1_900;
    let event_name = safe_reveal_text(event_name);
    // The footer must not promise every title when a track has none.
    let footer = if tracks.iter().all(|track| track.title.is_some()) {
        format!("\n\nEvery track, every title, and all credits are in <#{reveal_channel_id}>.")
    } else {
        format!("\n\nEvery track and all credits are in <#{reveal_channel_id}>.")
    };
    // D-106: the DM states how the album arrived, in the words of the one
    // album builder that the channel post also reads.
    let album_note = album_note
        .map(|note| format!("\n\n{note}"))
        .unwrap_or_default();
    let mut content = format!("{event_name} is live — the reveal is here.");
    let name = |id: &str, display: &str| {
        if id == user_id {
            "you".to_string()
        } else if display == crate::blocks::HIDDEN_CREDIT_NAME {
            "a removed participant".to_string()
        } else {
            safe_reveal_text(display).chars().take(40).collect()
        }
    };
    let mut lines = tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| {
            track.seed_owner == user_id
                || track.entries.iter().any(|entry| {
                    entry.participant_id == user_id && entry.status == AssignmentStatus::Submitted
                })
        })
        .map(|(index, track)| {
            let label = match &track.title {
                Some(title) => safe_reveal_text(title).chars().take(80).collect::<String>(),
                None if track.seed_owner == user_id => "Your track".to_string(),
                // D-141: a hidden credit is not a person's name.
                None if track.seed_owner_name == crate::blocks::HIDDEN_CREDIT_NAME => {
                    format!("Untitled track {}", index + 1)
                }
                None => crate::copy::possessive_track(
                    &safe_reveal_text(&track.seed_owner_name)
                        .chars()
                        .take(40)
                        .collect::<String>(),
                ),
            };
            let mut entries: Vec<&CreditEntry> = track
                .entries
                .iter()
                .filter(|entry| entry.status == AssignmentStatus::Submitted)
                .collect();
            entries.sort_by_key(|entry| entry.round);
            let mut path = vec![format!(
                "{} (seed)",
                name(&track.seed_owner, &track.seed_owner_name)
            )];
            path.extend(
                entries
                    .iter()
                    .map(|entry| name(&entry.participant_id, &entry.display_name)),
            );
            format!("• **{label}**: {}", path.join(" → "))
        })
        .collect::<Vec<_>>();
    // Discord reads 2,000 characters. Keep the album note and the footer and
    // drop the lines that do not fit, with one note that counts the rest.
    let more = |count: usize| format!("…and {count} more in the reveal channel.");
    let total = lines.len();
    let mut used = content.chars().count()
        + "\n\nWhere your tracks went:\n".chars().count()
        + album_note.chars().count()
        + footer.chars().count()
        + "\n\n".chars().count()
        + THANK_YOU.chars().count()
        + more(total).chars().count()
        + 1;
    let mut keep = total;
    for (index, line) in lines.iter().enumerate() {
        if used + line.chars().count() + 1 > LIMIT {
            keep = index;
            break;
        }
        used += line.chars().count() + 1;
    }
    if keep < total {
        lines.truncate(keep);
        lines.push(more(total - keep));
    }
    if !lines.is_empty() {
        content.push_str("\n\nWhere your tracks went:\n");
        content.push_str(&lines.join("\n"));
    }
    content.push_str(&album_note);
    content.push_str(&footer);
    content.push_str("\n\n");
    content.push_str(THANK_YOU);
    content
}

/// Build the host-only reveal package. The package contains names and comments.
/// It never contains file bytes or absolute paths. Audio is addressed by opaque
/// file id through the preview protocol.
pub fn reveal_package(db: &Db, event_id: &str) -> Result<RevealPackage, EngineError> {
    let event = load_event(db, event_id)?;
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let titles = TrackTitleRepo::list_for_event(db.conn(), event_id)?;
    let comments = TrackCommentRepo::list_for_event(db.conn(), event_id)?;
    // D-110: the host chose at the ban to leave this name out of the credits.
    let hidden = HiddenCreditRepo::list_for_event(db.conn(), event_id)?;
    let name_of = |user_id: &str| public_credit_name(&participants, &hidden, user_id);
    let comment_name_of = |user_id: &str| public_comment_author(&participants, &hidden, user_id);
    // D-102: what each version holds and what its editor changed.
    let summaries = crate::round_summary::summaries_for_event(db, event_id)?;
    let mut tracks = Vec::new();
    for track in TrackRepo::list_for_event(db.conn(), event_id)? {
        let mut credits = Vec::new();
        let mut stats = RevealStats::default();
        let mut contributors = std::collections::BTreeSet::new();
        contributors.insert(track.owner_id.clone());
        for assignment in assignments
            .iter()
            .filter(|assignment| assignment.track_code == track.code)
        {
            match assignment.status {
                AssignmentStatus::Submitted => {
                    let fill_in = crate::fill_in::is_fill_in_turn(event_id, assignment)
                        || participants
                            .iter()
                            .find(|participant| participant.user_id == assignment.participant_id)
                            .is_some_and(|participant| participant.role == Role::FillIn);
                    credits.push(CreditEntry {
                        round: assignment.round,
                        participant_id: assignment.participant_id.clone(),
                        display_name: name_of(&assignment.participant_id),
                        status: assignment.status,
                        fill_in,
                    });
                    stats.edits += 1;
                    if fill_in {
                        stats.fill_ins += 1;
                    }
                    contributors.insert(assignment.participant_id.clone());
                }
                AssignmentStatus::SkippedAfterClaim | AssignmentStatus::SkippedBeforeClaim => {
                    credits.push(CreditEntry {
                        round: assignment.round,
                        participant_id: String::new(),
                        display_name: "No edit".to_string(),
                        status: assignment.status,
                        fill_in: false,
                    });
                    stats.skips += 1;
                }
                _ => {}
            }
        }
        credits.sort_by_key(|entry| entry.round);
        stats.contributors = contributors.len() as u32;
        let track_comments = comments
            .iter()
            .filter(|comment| comment.track_code == track.code && comment.redacted_at.is_none())
            .map(|comment| RevealComment {
                id: comment.id.clone(),
                participant_id: comment.participant_id.clone(),
                author_name: comment_name_of(&comment.participant_id),
                kind: comment.kind.clone(),
                body: comment.body.clone(),
                created_at: comment.created_at,
            })
            .collect();
        // MSW-127: a quarantined version is out of the album, so it is out of
        // the reveal too. The bytes stay on this computer.
        let files = FileRepo::list_live_for_track(db.conn(), event_id, &track.code)?;
        let final_version = files.last().map(|file| file.version).unwrap_or(0);
        let versions = files
            .iter()
            .map(|file| {
                let round = assignments
                    .iter()
                    .find(|assignment| {
                        assignment.track_code == track.code
                            && assignment.participant_id == file.holder_id
                            && assignment.status == AssignmentStatus::Submitted
                    })
                    .map(|assignment| assignment.round);
                RevealVersion {
                    version: file.version,
                    holder_id: file.holder_id.clone(),
                    holder_name: name_of(&file.holder_id),
                    role: if file.version == 1 {
                        RevealVersionRole::Seed
                    } else {
                        RevealVersionRole::Edit
                    },
                    round,
                    file_id: file.id.clone(),
                    extension: file.extension.clone(),
                    created_at: file.created_at,
                    playable: is_playable(&file.extension),
                    final_version: file.version == final_version,
                    extra_material: file.extra_material,
                    imported_by_host: file.source == "host_import",
                    summary: summaries.get(&file.id).cloned(),
                }
            })
            .collect();
        tracks.push(RevealTrack {
            position: 0,
            track_code: track.code.clone(),
            title: titles
                .iter()
                .find(|title| title.track_code == track.code)
                .map(|title| title.title.clone()),
            seed_owner_id: track.owner_id.clone(),
            seed_owner_name: name_of(&track.owner_id),
            credits,
            comments: track_comments,
            versions,
            stats,
        });
    }
    let order = album_order(
        &tracks
            .iter()
            .map(|track| track.track_code.clone())
            .collect::<Vec<_>>(),
        event.seed,
    );
    let mut album = Vec::with_capacity(tracks.len());
    for (index, code) in order.iter().enumerate() {
        if let Some(mut track) = tracks
            .iter()
            .find(|track| &track.track_code == code)
            .cloned()
        {
            track.position = index as u32 + 1;
            album.push(track);
        }
    }
    // The host reads the exact channel posts before the publish. Build them
    // from the same album so the preview cannot drift from the reveal.
    let credits: Vec<TrackCredits> = album
        .iter()
        .map(|track| TrackCredits {
            track_code: track.track_code.clone(),
            title: track.title.clone(),
            seed_owner: track.seed_owner_id.clone(),
            seed_owner_name: track.seed_owner_name.clone(),
            entries: track.credits.clone(),
            comments: track.comments.clone(),
            bside_holders: track
                .versions
                .iter()
                .filter(|version| version.extra_material)
                .map(|version| version.holder_id.clone())
                .collect(),
        })
        .collect();
    let settings = parse_settings(&event)?;
    let posts = reveal_messages(&event.name, &credits, settings.mode, None);
    Ok(RevealPackage {
        event_name: event.name,
        event_state: event.state,
        published: matches!(event.state, EventState::Reveal | EventState::Archived),
        album,
        posts,
    })
}

fn is_playable(extension: &str) -> bool {
    matches!(
        extension,
        "it" | "mptm" | "xm" | "mod" | "s3m" | "mtm" | "669" | "wav" | "flac" | "mp3" | "ogg"
    )
}

/// Build the reveal ZIP: one final audio file per track plus a credits JSON.
pub fn reveal_zip(db: &Db, store: &BlobStore, event_id: &str) -> Result<Vec<u8>, EngineError> {
    let package = reveal_package(db, event_id)?;
    let event = load_event(db, event_id)?;
    let mode = parse_settings(&event)?.mode;
    // Classic credits name the round index; queue credits name the wave.
    let credit_json = |credit: &CreditEntry| {
        let mut entry = serde_json::json!({
            "name": credit.display_name,
            "status": format!("{:?}", credit.status),
            "fillIn": credit.fill_in,
        });
        if mode == Mode::Queue {
            entry["wave"] = serde_json::json!(credit.round + 1);
        } else {
            // D-116: Round 1 is the seed round, so the first exchange round
            // is Round 2. The reveal post and the credits agree.
            entry["round"] = serde_json::json!(credit.round + 2);
        }
        entry
    };
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut manifest = Vec::new();
    for track in &package.album {
        let final_version = track
            .versions
            .iter()
            .find(|version| version.final_version)
            .or_else(|| track.versions.last());
        let Some(version) = final_version else {
            continue;
        };
        let file = FileRepo::get(db.conn(), &version.file_id)?
            .ok_or_else(|| EngineError::NoFile(track.track_code.clone()))?;
        let bytes = store.read(&file.sha256)?;
        // D-113: the album is participant-facing, so it names a track by the
        // final editor's title or the owner's track, never by its code.
        let label = album_track_label(track.title.as_deref(), &track.seed_owner_name);
        let part = crate::copy::file_part(&label, "track");
        let name = format!("{:02}_{}.{}", track.position, part, version.extension);
        writer
            .start_file(&name, options)
            .map_err(|error| EngineError::RevealZip(error.to_string()))?;
        std::io::Write::write_all(&mut writer, &bytes)
            .map_err(|error| EngineError::RevealZip(error.to_string()))?;
        // D-053: a version that a rewind replaced is a credited B-side. Keep
        // it beside the final track, never instead of it.
        let mut extras = Vec::new();
        for extra in track
            .versions
            .iter()
            .filter(|version| version.extra_material)
        {
            let extra_file = FileRepo::get(db.conn(), &extra.file_id)?
                .ok_or_else(|| EngineError::NoFile(track.track_code.clone()))?;
            let extra_bytes = store.read(&extra_file.sha256)?;
            let extra_name = format!(
                "{:02}_{}_bside_v{}.{}",
                track.position, part, extra.version, extra.extension
            );
            writer
                .start_file(&extra_name, options)
                .map_err(|error| EngineError::RevealZip(error.to_string()))?;
            std::io::Write::write_all(&mut writer, &extra_bytes)
                .map_err(|error| EngineError::RevealZip(error.to_string()))?;
            extras.push(serde_json::json!({
                "version": extra.version,
                "holder": extra.holder_name,
                "file": extra_name,
            }));
        }
        manifest.push(serde_json::json!({
            "position": track.position,
            "trackLabel": label,
            "title": track.title,
            "seedOwner": track.seed_owner_name,
            "file": name,
            "credits": track.credits.iter().map(credit_json).collect::<Vec<_>>(),
            "versions": track
                .versions
                .iter()
                .filter(|version| !version.extra_material)
                .map(version_json)
                .collect::<Vec<_>>(),
            "extras": extras,
        }));
    }
    // REQ-REVEAL-004: the cover is an image made from the event title and the
    // credits, so the album opens with the names (MSW-282).
    writer
        .start_file("cover.svg", options)
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    std::io::Write::write_all(&mut writer, reveal_cover(&package).as_bytes())
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    // D-137: the host's art ships beside the generated cover.
    if let Some(art) = AlbumArtRepo::get(db.conn(), event_id)? {
        let bytes = store.read(&art.sha256)?;
        writer
            .start_file(format!("album-art.{}", art.extension), options)
            .map_err(|error| EngineError::RevealZip(error.to_string()))?;
        std::io::Write::write_all(&mut writer, &bytes)
            .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    }
    writer
        .start_file("README.txt", options)
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    let readme = format!(
        "{}\n\nFinal tracks and credits from Monsquaz Swap.\n",
        package.event_name
    );
    std::io::Write::write_all(&mut writer, readme.as_bytes())
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    writer
        .start_file("credits.json", options)
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    let body = serde_json::to_vec_pretty(&manifest)?;
    std::io::Write::write_all(&mut writer, &body)
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    writer
        .finish()
        .map(|cursor| cursor.into_inner())
        .map_err(|error| EngineError::RevealZip(error.to_string()))
}

/// One version of a track in the ZIP credits (D-102): who delivered it, its
/// length, and what it changed. The album is public after the reveal, so the
/// summary can travel with it then. A fact that the bot did not measure is
/// null. The new names are not in the album: they are the host's check.
fn version_json(version: &RevealVersion) -> serde_json::Value {
    let summary = version
        .summary
        .as_ref()
        .filter(|summary| summary.summarised);
    serde_json::json!({
        "version": version.version,
        "by": version.holder_name,
        "length": summary.and_then(|summary| summary.length.clone()),
        "change": summary.and_then(|summary| summary.change.clone()),
    })
}

/// The cover image of the reveal ZIP (REQ-REVEAL-004, MSW-282). It is an SVG
/// built from the event name and the credits, so it needs no image library
/// and no network. The font is the reader's own sans-serif face.
fn reveal_cover(package: &RevealPackage) -> String {
    let event_name = escape_xml(&package.event_name);
    let mut rows = String::new();
    let mut y = 260;
    for track in &package.album {
        // D-113/D-125: the code stays internal, so an untitled track reads
        // as "<owner>'s track" on the cover, never as a code.
        let title = escape_xml(&album_track_label(
            track.title.as_deref(),
            &track.seed_owner_name,
        ));
        let editors = track
            .credits
            .iter()
            .filter(|credit| credit.status == AssignmentStatus::Submitted)
            .map(|credit| escape_xml(&credit.display_name))
            .collect::<Vec<_>>();
        let credit_line = if editors.is_empty() {
            format!("Seed: {}", escape_xml(&track.seed_owner_name))
        } else {
            format!(
                "Seed: {} · Edits: {}",
                escape_xml(&track.seed_owner_name),
                editors.join(", ")
            )
        };
        rows.push_str(&format!(
            "<text x=\"80\" y=\"{y}\" font-size=\"34\" fill=\"#f5f1e8\">{:02}  {title}</text>\n\
             <text x=\"80\" y=\"{}\" font-size=\"22\" fill=\"#9aa4b2\">{credit_line}</text>\n",
            track.position,
            y + 32
        ));
        y += 84;
    }
    let height = y.max(360);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1200\" height=\"{height}\" viewBox=\"0 0 1200 {height}\">\n\
         <rect width=\"1200\" height=\"{height}\" fill=\"#0b1020\"/>\n\
         <text x=\"80\" y=\"120\" font-size=\"64\" fill=\"#f5f1e8\" font-family=\"sans-serif\">{event_name}</text>\n\
         <text x=\"80\" y=\"170\" font-size=\"26\" fill=\"#9aa4b2\" font-family=\"sans-serif\">An album from Monsquaz Swap · {tracks} tracks</text>\n\
         {rows}</svg>\n",
        tracks = package.album.len(),
    )
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod reveal_tests {
    use super::*;

    use crate::settings::Mode;
    use swap_core::{AssignmentStatus, Readiness};

    fn person(user_id: &str, name: &str, membership: Membership) -> ParticipantRecord {
        ParticipantRecord {
            event_id: "evt".to_string(),
            user_id: user_id.to_string(),
            display_name: name.to_string(),
            role: Role::Participant,
            membership,
            readiness: Readiness::Ready,
            timezone: "UTC".to_string(),
            max_handoffs: 3,
            created_at: 1,
            updated_at: 1,
        }
    }

    // scenario: A removed participant's comment says "a removed participant"
    #[test]
    fn a_removed_or_hidden_person_is_not_named_in_the_public_reveal() {
        let people = [
            person("u-removed", "Real Name", Membership::Removed),
            person("u-left", "Left Name", Membership::Left),
            person("u-hidden", "Hidden Name", Membership::Active),
            person("u-active", "Active Name", Membership::Active),
        ];
        let hidden = ["u-hidden".to_string()];
        // D-110: the host did not hide this credit at the ban, so it stays.
        assert_eq!(
            public_credit_name(&people, &hidden, "u-removed"),
            "Real Name"
        );
        assert_eq!(
            public_credit_name(&people, &hidden, "u-hidden"),
            crate::blocks::HIDDEN_CREDIT_NAME
        );
        assert_eq!(public_credit_name(&people, &hidden, "u-left"), "Left Name");
        assert_eq!(
            public_credit_name(&people, &hidden, "u-active"),
            "Active Name"
        );
        assert_eq!(
            public_comment_author(&people, &hidden, "u-removed"),
            "a removed participant"
        );
        assert_eq!(
            public_comment_author(&people, &hidden, "u-hidden"),
            "a removed participant"
        );
        assert_eq!(
            public_comment_author(&people, &hidden, "u-left"),
            "Left Name"
        );
        assert_eq!(
            public_comment_author(&people, &hidden, HOST_COMMENT_AUTHOR),
            "Host"
        );
    }

    #[test]
    fn a_reveal_dm_names_the_titles_and_the_seed_owner() {
        let track = TrackCredits {
            track_code: "S7F3A".to_string(),
            title: Some("Midnight Draft".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![CreditEntry {
                round: 0,
                participant_id: "u2".to_string(),
                display_name: "Editor".to_string(),
                status: AssignmentStatus::Submitted,
                fill_in: false,
            }],
            comments: Vec::new(),
            bside_holders: Vec::new(),
        };
        let content = reveal_dm_content(
            "Reveal",
            "channel-1",
            std::slice::from_ref(&track),
            "u2",
            None,
        );
        // D-113 item 5: the full path, in order, with the reader as "you".
        assert!(
            content.contains("• **Midnight Draft**: Seed (seed) → you"),
            "{content}"
        );
        assert!(!content.contains("S7F3A"), "{content}");
        assert!(
            content.contains("Every track, every title, and all credits are in <#channel-1>."),
            "{content}"
        );
    }

    #[test]
    fn an_untitled_reveal_dm_names_the_seed_owner_and_no_code() {
        let track = TrackCredits {
            track_code: "S7F3A".to_string(),
            title: None,
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![CreditEntry {
                round: 0,
                participant_id: "u2".to_string(),
                display_name: "Editor".to_string(),
                status: AssignmentStatus::Submitted,
                fill_in: false,
            }],
            comments: Vec::new(),
            bside_holders: Vec::new(),
        };
        let content = reveal_dm_content(
            "Reveal",
            "channel-1",
            std::slice::from_ref(&track),
            "u2",
            None,
        );
        assert!(
            content.contains("• **Seed's track**: Seed (seed) → you"),
            "{content}"
        );
        assert!(!content.contains("S7F3A"), "{content}");
        assert!(!content.contains("every title"), "{content}");
        // The seed owner sees their own track with its whole path. D-122:
        // "seed" names only the Round 1 file, the path step.
        let own = reveal_dm_content("Reveal", "channel-1", &[track], "u1", None);
        assert!(
            own.contains("• **Your track**: you (seed) → Editor"),
            "{own}"
        );
        assert!(
            content.contains("Every track and all credits are in <#channel-1>."),
            "{content}"
        );
    }

    #[test]
    fn a_hidden_untitled_seed_is_not_named_in_the_reveal_dm() {
        let mut track = skipped_track(0);
        track.title = None;
        track.seed_owner_name = crate::blocks::HIDDEN_CREDIT_NAME.to_string();
        let content = reveal_dm_content("Reveal", "channel-1", &[track], "u2", None);
        assert!(content.contains("• **Untitled track 1**"), "{content}");
        assert!(!content.contains("**Removed participant"), "{content}");
    }

    #[test]
    fn a_reveal_dm_respects_the_discord_limit() {
        let tracks = (0..20)
            .map(|index| TrackCredits {
                track_code: format!("SAAAA{index}"),
                title: Some("T".repeat(80)),
                seed_owner: "u1".to_string(),
                seed_owner_name: "Seed".to_string(),
                entries: vec![CreditEntry {
                    round: index as u32,
                    participant_id: "u2".to_string(),
                    display_name: "Editor".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: false,
                }],
                comments: Vec::new(),
                bside_holders: Vec::new(),
            })
            .collect::<Vec<_>>();
        let content = reveal_dm_content("Reveal", "channel-1", &tracks, "u2", None);
        assert!(content.chars().count() <= 1_900);
        let shown = content.matches("• **").count();
        assert!(shown < 20, "{content}");
        assert!(
            content.contains(&format!("…and {} more in the reveal channel.", 20 - shown)),
            "{content}"
        );
        assert!(content.contains("<#channel-1>"));
    }

    #[test]
    fn reveal_messages_respect_the_discord_limit() {
        let track = TrackCredits {
            track_code: "SAAAA".to_string(),
            title: Some("A title".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![CreditEntry {
                round: 0,
                participant_id: "u2".to_string(),
                display_name: "x".repeat(3_000),
                status: AssignmentStatus::Submitted,
                fill_in: false,
            }],
            comments: Vec::new(),
            bside_holders: Vec::new(),
        };
        let messages = reveal_messages("Long reveal", &[track], Mode::Classic, None);
        assert!(messages.len() > 1);
        assert!(
            messages
                .iter()
                .all(|message| message.chars().count() <= 1_900)
        );
    }

    // scenario: Comments are published with attribution
    #[test]
    fn reveal_messages_include_titles_step_ins_and_comments() {
        let track = TrackCredits {
            track_code: "SAAAA".to_string(),
            title: Some("Midnight Draft".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![
                CreditEntry {
                    round: 0,
                    participant_id: "u2".to_string(),
                    display_name: "Editor".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: true,
                },
                CreditEntry {
                    round: 1,
                    participant_id: String::new(),
                    display_name: "No edit".to_string(),
                    status: AssignmentStatus::SkippedAfterClaim,
                    fill_in: false,
                },
            ],
            comments: vec![RevealComment {
                id: "comment-1".to_string(),
                participant_id: "u2".to_string(),
                author_name: "Editor".to_string(),
                kind: "comment".to_string(),
                body: "A great bassline.".to_string(),
                created_at: 10,
            }],
            bside_holders: Vec::new(),
        };
        let messages = reveal_messages("Reveal", &[track], Mode::Classic, None);
        let text = messages.join("\n");
        assert!(text.contains(
            "**Midnight Draft**\nStarted by Seed · edited by R2 Editor (stepped in) · 1 skipped turn"
        ));
        assert!(text.contains("Editor: A great bassline."));
        assert!(!text.contains("No edit"));
    }

    fn skipped_track(skips: usize) -> TrackCredits {
        let mut entries = vec![CreditEntry {
            round: 0,
            participant_id: "u2".to_string(),
            display_name: "Editor".to_string(),
            status: AssignmentStatus::Submitted,
            fill_in: false,
        }];
        for index in 0..skips {
            entries.push(CreditEntry {
                round: 1 + index as u32,
                participant_id: format!("s{index}"),
                display_name: format!("Skipper {index}"),
                status: AssignmentStatus::SkippedBeforeClaim,
                fill_in: false,
            });
        }
        TrackCredits {
            track_code: "SAAAA".to_string(),
            title: None,
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries,
            comments: Vec::new(),
            bside_holders: Vec::new(),
        }
    }

    // The default reveal shows skips as an anonymous count (REQ-ANON-006).
    // scenario: Skips show as an anonymous count
    #[test]
    fn the_default_reveal_post_counts_skips_without_names() {
        let post =
            |skips| reveal_messages("R", &[skipped_track(skips)], Mode::Classic, None).join("\n");
        let close = |text: &str| format!("{text}\n\n{THANK_YOU}");
        assert!(post(0).ends_with(&close("Started by Seed · edited by R2 Editor")));
        assert!(post(1).ends_with(&close(
            "Started by Seed · edited by R2 Editor · 1 skipped turn"
        )));
        let two = post(2);
        assert!(two.ends_with(&close(
            "Started by Seed · edited by R2 Editor · 2 skipped turns"
        )));
        assert!(!two.contains("Skipper"));
    }

    // scenario: The queue reveal post names no batch
    #[test]
    fn the_queue_reveal_post_lists_editors_in_order_without_a_batch() {
        let post = reveal_messages("R", &[skipped_track(0)], Mode::Queue, None).join("\n");
        assert!(
            post.ends_with(&format!(
                "Started by Seed · edited by Editor\n\n{THANK_YOU}"
            )),
            "{post}"
        );
        assert!(!post.contains("Batch"), "{post}");
    }

    // D-122: the post names an untitled track "<owner>'s track", not a seed.
    #[test]
    fn an_untitled_reveal_post_names_the_owner_track() {
        let mut track = skipped_track(0);
        track.title = None;
        let post = reveal_messages("R", &[track], Mode::Classic, None).join("\n");
        assert!(post.contains("**Untitled · Seed's track**"), "{post}");
        assert!(!post.contains("'s seed"), "{post}");
    }

    #[test]
    fn a_hidden_untitled_label_is_not_a_name() {
        assert_eq!(
            album_track_label(None, crate::blocks::HIDDEN_CREDIT_NAME),
            "Untitled track"
        );
        assert_eq!(album_track_label(None, "Mira"), "Mira's track");
        assert_eq!(album_track_label(Some("Low Tide"), "Mira"), "Low Tide");
    }

    #[test]
    fn a_hidden_untitled_track_does_not_read_as_a_persons_name() {
        let mut track = skipped_track(0);
        track.title = None;
        track.seed_owner_name = crate::blocks::HIDDEN_CREDIT_NAME.to_string();
        let post = reveal_messages("R", &[track], Mode::Classic, None).join("\n");
        assert!(post.contains("**Untitled track 1**"), "{post}");
        assert!(!post.contains("Removed participant’s track"), "{post}");
    }

    #[test]
    fn the_reveal_post_lists_passes_in_order_and_marks_a_bside() {
        let track = TrackCredits {
            track_code: "SAAAA".to_string(),
            title: Some("Midnight Draft".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![
                CreditEntry {
                    round: 2,
                    participant_id: "u4".to_string(),
                    display_name: "Cara".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: false,
                },
                CreditEntry {
                    round: 0,
                    participant_id: "u2".to_string(),
                    display_name: "Alice".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: false,
                },
                CreditEntry {
                    round: 1,
                    participant_id: "u3".to_string(),
                    display_name: "Bob".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: false,
                },
            ],
            comments: Vec::new(),
            bside_holders: vec!["u3".to_string()],
        };
        let text = reveal_messages("Reveal", &[track], Mode::Classic, None).join("\n");
        assert!(
            text.contains("Started by Seed · edited by R2 Alice · R3 Bob (B-side) · R4 Cara"),
            "{text}"
        );
    }

    #[test]
    fn reveal_messages_do_not_allow_mentions_or_control_characters() {
        let track = TrackCredits {
            track_code: "SAAAA".to_string(),
            title: Some("@everyone\nReal".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "<@123>".to_string(),
            entries: vec![CreditEntry {
                round: 0,
                participant_id: "u2".to_string(),
                display_name: "Editor".to_string(),
                status: AssignmentStatus::Submitted,
                fill_in: false,
            }],
            comments: vec![RevealComment {
                id: "comment-1".to_string(),
                participant_id: "u2".to_string(),
                author_name: "Editor".to_string(),
                kind: "comment".to_string(),
                body: "@here look".to_string(),
                created_at: 10,
            }],
            bside_holders: Vec::new(),
        };
        let text = reveal_messages("Event @everyone", &[track], Mode::Classic, None).join("\n");
        assert!(!text.contains("@everyone"));
        assert!(!text.contains("@here"));
        assert!(!text.contains("<@123>"));
        assert!(text.contains("@ everyone"));
        assert!(text.contains("@ here"));
        assert!(text.contains("< @123>"));
    }
}

#[cfg(test)]
mod version_json_tests {
    use super::{RevealVersion, RevealVersionRole, version_json};
    use crate::round_summary::ChangeSummary;

    fn version(summary: Option<ChangeSummary>) -> RevealVersion {
        RevealVersion {
            version: 2,
            holder_id: "u-noor".to_string(),
            holder_name: "Noor".to_string(),
            role: RevealVersionRole::Edit,
            round: Some(0),
            file_id: "evt:S1:2".to_string(),
            extension: "it".to_string(),
            created_at: 1,
            playable: true,
            final_version: true,
            extra_material: false,
            imported_by_host: false,
            summary,
        }
    }

    // scenario: The album credits say what each version changed
    #[test]
    fn the_album_credits_carry_the_length_and_the_change_and_no_new_name() {
        let entry = version_json(&version(Some(ChangeSummary {
            length: Some("3:04".to_string()),
            change: Some("12 s longer · 1 sample added".to_string()),
            new_names: vec!["Riser".to_string()],
            summarised: true,
        })));
        assert_eq!(
            entry,
            serde_json::json!({
                "version": 2,
                "by": "Noor",
                "length": "3:04",
                "change": "12 s longer · 1 sample added",
            })
        );
        assert!(!entry.to_string().contains("Riser"));
    }

    #[test]
    fn a_version_that_was_not_measured_has_null_facts() {
        for summary in [None, Some(ChangeSummary::default())] {
            let entry = version_json(&version(summary));
            assert!(entry["length"].is_null());
            assert!(entry["change"].is_null());
            assert_eq!(entry["by"], "Noor");
        }
    }
}
