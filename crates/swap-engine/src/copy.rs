//! Participant copy that more than one place sends.

/// Put the event name first, so two swaps stay apart in a DM list (MSW-251).
/// A message that already names the event keeps its text.
pub(crate) fn name_event(event_name: &str, content: &str) -> String {
    let name = event_name.trim();
    if name.is_empty() || content.starts_with(name) {
        content.to_string()
    } else {
        format!("{name}: {content}")
    }
}

/// How a participant message names a track (D-113): by the reader's own turn,
/// never by a track code. Classic names the real round (D-116); the queue
/// names the person's own claim number in the event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnName {
    Round(u32),
    Turn(u32),
}

impl TurnName {
    /// "your Round 3 track" or "your turn 2", inside a sentence.
    pub fn your(self) -> String {
        match self {
            Self::Round(round) => format!("your Round {round} track"),
            Self::Turn(turn) => format!("your turn {turn}"),
        }
    }

    /// The same name at the start of a sentence.
    pub fn your_start(self) -> String {
        let mut text = self.your();
        text.replace_range(..1, "Y");
        text
    }

    /// "R3" or "T2" for a delivered file name.
    pub fn short(self) -> String {
        match self {
            Self::Round(round) => format!("R{round}"),
            Self::Turn(turn) => format!("T{turn}"),
        }
    }
}

/// True when a queue assignment counts as one of the person's turns. The
/// status screen and every message use this one rule, so a revoked or
/// replaced turn never gets a number (R7 participant S10).
pub(crate) fn counted_claim(status: swap_core::AssignmentStatus) -> bool {
    !matches!(
        status,
        swap_core::AssignmentStatus::Offered
            | swap_core::AssignmentStatus::Expired
            | swap_core::AssignmentStatus::SkippedBeforeClaim
            | swap_core::AssignmentStatus::Revoked
            | swap_core::AssignmentStatus::Superseded
    )
}

/// The person's own claim number for one queue assignment, in claim order.
/// A live offer is the next number. `None` for a turn that never counts.
pub(crate) fn queue_turn_number(
    assignments: &[swap_db::AssignmentRecord],
    target: &swap_db::AssignmentRecord,
) -> Option<u32> {
    if !counted_claim(target.status) && target.status != swap_core::AssignmentStatus::Offered {
        return None;
    }
    let mut claims: Vec<(i64, &str)> = assignments
        .iter()
        .filter(|other| other.participant_id == target.participant_id)
        .filter(|other| counted_claim(other.status))
        .filter_map(|other| other.claimed_at.map(|at| (at, other.id.as_str())))
        .collect();
    claims.sort_unstable();
    let number = match target.claimed_at {
        Some(at) => claims
            .iter()
            .filter(|(other_at, id)| (*other_at, *id) <= (at, target.id.as_str()))
            .count(),
        None => claims.len() + 1,
    };
    Some(u32::try_from(number.max(1)).unwrap_or(u32::MAX))
}

/// The name of one turn for its holder. The queue counts the person's claims
/// in time order; an unclaimed queue offer is the next number.
pub(crate) fn turn_name(
    conn: &swap_db::Connection,
    assignment: &swap_db::AssignmentRecord,
) -> TurnName {
    let queue = swap_db::EventRepo::get(conn, &assignment.event_id)
        .ok()
        .flatten()
        .and_then(|event| crate::engine::parse_settings(&event).ok())
        .is_some_and(|settings| settings.mode == crate::settings::Mode::Queue);
    if !queue {
        return TurnName::Round(assignment.round + 2);
    }
    let assignments =
        swap_db::AssignmentRepo::list_for_event(conn, &assignment.event_id).unwrap_or_default();
    let number = queue_turn_number(&assignments, assignment).unwrap_or(1);
    TurnName::Turn(number)
}

/// How a host-facing text names a track (D-113, D-122): by its owner, as
/// "Mira's track". "Seed" names only the Round 1 file. The host can see who
/// owns what. Machine fields keep the code.
pub fn track_label(conn: &swap_db::Connection, event_id: &str, track_code: &str) -> String {
    swap_db::TrackRepo::get(conn, event_id, track_code)
        .ok()
        .flatten()
        .and_then(|track| swap_db::ParticipantRepo::get(conn, event_id, &track.owner_id).ok())
        .flatten()
        .map(|owner| possessive_track(&owner.display_name))
        .unwrap_or_else(|| "a track with no known owner".to_string())
}

/// "1 hour", "6 hours".
pub fn hours(count: i64) -> String {
    format!("{count} hour{}", if count == 1 { "" } else { "s" })
}

/// "1 more hour", "6 more hours".
pub fn more_hours(count: i64) -> String {
    format!("{count} more hour{}", if count == 1 { "" } else { "s" })
}

/// "Mira's track", or "James' track" for a name that ends in s (D-122).
pub fn possessive_track(name: &str) -> String {
    format!("{} track", possessive(name))
}

/// "Mira's seed": only for the Round 1 file itself, such as the seed review
/// card and the reveal path (D-115, D-122).
pub fn possessive_seed(name: &str) -> String {
    format!("{} seed", possessive(name))
}

fn possessive(name: &str) -> String {
    let name = name.trim();
    if name.ends_with('s') || name.ends_with('S') {
        format!("{name}'")
    } else {
        format!("{name}'s")
    }
}

/// The host label with the round, when the round helps: "Mira's track,
/// Round 3".
pub fn track_label_in_round(
    conn: &swap_db::Connection,
    event_id: &str,
    track_code: &str,
    round_no: u32,
) -> String {
    format!(
        "{}, Round {round_no}",
        track_label(conn, event_id, track_code)
    )
}

/// A part of a file name: ASCII letters, digits, `-`, and `_`. Common Latin
/// letters become ASCII first (D-122: "Åsa" becomes "Asa"); every other
/// character becomes `-`, and runs of `-` collapse. Fewer than 2 letters or
/// digits give the fallback.
pub(crate) fn file_part(value: &str, fallback: &str) -> String {
    let mut out = String::new();
    for character in value.trim().chars() {
        let ascii = ascii_letters(character);
        let parts: Vec<char> = match ascii {
            Some(letters) => letters.chars().collect(),
            None if character.is_ascii_alphanumeric() || character == '_' => vec![character],
            None => vec!['-'],
        };
        for character in parts {
            if character == '-' && (out.is_empty() || out.ends_with('-')) {
                continue;
            }
            out.push(character);
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.chars().filter(char::is_ascii_alphanumeric).count() < 2 {
        fallback.to_string()
    } else {
        out
    }
}

/// The ASCII form of a common Latin letter with a mark (D-122). A small local
/// table; a letter outside it becomes `-`.
fn ascii_letters(character: char) -> Option<&'static str> {
    Some(match character {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ą' => "a",
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ą' => "A",
        'æ' => "ae",
        'Æ' => "AE",
        'ç' | 'ć' | 'č' => "c",
        'Ç' | 'Ć' | 'Č' => "C",
        'ď' | 'đ' | 'ð' => "d",
        'Ď' | 'Đ' | 'Ð' => "D",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => "e",
        'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ę' | 'Ě' => "E",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' => "i",
        'Ì' | 'Í' | 'Î' | 'Ï' | 'Ī' | 'İ' => "I",
        'ł' => "l",
        'Ł' => "L",
        'ñ' | 'ń' | 'ň' => "n",
        'Ñ' | 'Ń' | 'Ň' => "N",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' | 'Ő' => "O",
        'œ' => "oe",
        'Œ' => "OE",
        'ř' => "r",
        'Ř' => "R",
        'ś' | 'š' | 'ş' => "s",
        'Ś' | 'Š' | 'Ş' => "S",
        'ß' => "ss",
        'ť' | 'ţ' => "t",
        'Ť' | 'Ţ' => "T",
        'þ' => "th",
        'Þ' => "TH",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ū' | 'Ů' | 'Ű' => "U",
        'ý' | 'ÿ' => "y",
        'Ý' | 'Ÿ' => "Y",
        'ź' | 'ż' | 'ž' => "z",
        'Ź' | 'Ż' | 'Ž' => "Z",
        _ => return None,
    })
}

/// The delivered file name (D-113): `<Event>-R3-<Recipient>.it` in classic,
/// `<Event>-T2-<Recipient>.it` in the queue. No track code.
pub fn delivered_file_name(
    event: &str,
    turn: TurnName,
    recipient: &str,
    extension: &str,
) -> String {
    format!(
        "{}-{}-{}.{}",
        file_part(event, "Swap"),
        turn.short(),
        file_part(recipient, "You"),
        extension.trim_start_matches('.')
    )
}

/// The delivered name of the starter pack (D-116, R4 participant S6): it is
/// the Round 1 input, so rounds mode names it `<Event>-R1-<Recipient>.<ext>`.
/// Queue mode has no rounds and uses `Pack` in that place. The extension of
/// the host's file stays, so a zip is still a zip.
pub fn pack_file_name(event: &str, queue: bool, recipient: &str, host_filename: &str) -> String {
    let extension = host_filename
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .filter(|extension| {
            !extension.is_empty() && extension.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or("zip");
    if queue {
        format!(
            "{}-Pack-{}.{}",
            file_part(event, "Swap"),
            file_part(recipient, "You"),
            extension.to_ascii_lowercase()
        )
    } else {
        delivered_file_name(
            event,
            TurnName::Round(1),
            recipient,
            &extension.to_ascii_lowercase(),
        )
    }
}

/// The pause answer (D-117): it names the turns that the person gives up.
/// In classic, a paused person's planned turns in later rounds become empty
/// cells when those rounds open, so the answer names the rounds.
pub fn paused_text(rounds: &[u32]) -> String {
    format!(
        "Paused. {} Your current track and its deadline do not change. Press Resume offers on your track card, or open /swap status in the event server and press Resume offers, when you are ready.",
        given_up(rounds)
    )
}

fn given_up(rounds: &[u32]) -> String {
    match rounds {
        [] => "You get no new offers.".to_string(),
        [only] => format!("While you stay paused, you give up your planned turn in Round {only}."),
        [rest @ .., last] => format!(
            "While you stay paused, you give up your planned turns in Round {} and Round {last}.",
            rest.iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", Round ")
        ),
    }
}

/// The question before a pause from the track card (S7). It names what the
/// person gives up, as the answer will, before anything changes.
pub fn pause_confirm(rounds: &[u32]) -> String {
    let given_up = match rounds {
        [] => "You get no new offers until you resume. You give up no planned turn.".to_string(),
        rounds => given_up(rounds),
    };
    format!("Pause offers? {given_up} Your current track and its deadline do not change.")
}

/// A pause or resume that did not work, in plain words (S7). The person
/// never reads engine text.
pub const PAUSE_NOT_RUNNING: &str = "This swap is not running now. Nothing changed.";
pub const PAUSE_NOT_IN: &str = "You are not in this swap. Nothing changed.";
pub const PAUSE_FAILED: &str = "That did not work. Nothing changed. Try again in a minute.";

/// The DM when the host sets away dates (D-117, R3 M4, D-126). Away dates
/// exist only before the roster lock. The start DM names the rounds that the
/// schedule gives the person no turn in.
pub fn away_text(starts_at: i64, ends_at: i64) -> String {
    format!(
        "The host marked you away from <t:{starts_at}:f> to <t:{ends_at}:f>. You get no turn in a round that overlaps these dates. When the schedule starts, the bot tells you which rounds those are. Ask the host if the dates are wrong."
    )
}

/// The DM at the start to a person with away dates (D-117, R3 M4). It names
/// every round in which the person has no turn.
pub fn away_rounds(rounds: &[u32]) -> String {
    match rounds {
        [] => "The schedule has started. You have a turn in every round, so your away dates take no turn.".to_string(),
        [only] => format!(
            "The schedule has started. You have no turn in Round {only}, so no track arrives for you in that round."
        ),
        [rest @ .., last] => format!(
            "The schedule has started. You have no turn in Round {} and Round {last}, so no track arrives for you in those rounds.",
            rest.iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", Round ")
        ),
    }
}

/// The one DM after an auto-skip (D-117). It names the turn and that the
/// person need not send a file.
pub fn auto_skipped(turn: TurnName) -> String {
    format!(
        "The time for {} ran out, so the bot skipped it. You do not need to send a file. You will not get this track again.",
        turn.your()
    )
}

/// The answer to a newer file after the track went on (D-121 amendment,
/// R3 M1). The next person already edits the stored file.
pub fn turn_moved_on(turn: TurnName) -> String {
    format!(
        "{} already went on to the next person, so this file was not stored. The file you sent before counts.",
        turn.your_start()
    )
}

/// The line after a pending extension request when auto-skip is on (R3 S6).
/// It starts with a space, so it follows the request sentence.
pub fn pending_extension_skip(skip_at: i64) -> String {
    format!(" If the host does not answer, the bot skips this turn at <t:{skip_at}:F>.")
}

/// The answers to the note form (D-117).
pub const NOTE_SAVED: &str =
    "Saved. Your note shows next to your edit at the reveal. Press Add a note again to change it.";
pub const NOTE_CLEARED: &str = "Your note is gone. Nothing shows next to your edit at the reveal.";
pub const NOTE_TOO_LONG: &str = "Use a note of at most 300 characters.";
pub const NOTE_CLOSED: &str = "The reveal happened, so the note cannot change now.";

/// The answer to an old timezone button (D-117). Discord shows every time in
/// the reader's own zone, so the bot needs no timezone.
pub const TIMEZONE_GONE: &str =
    "The bot no longer asks for a timezone. Every time in these messages shows in your own time.";

/// The answer to Title before naming opens in a queue (D-125: the final
/// editor names each track when the queue stops or finishes).
pub const QUEUE_TITLE_NOT_YET: &str = "The queue is still running. The last editor names each track when the queue stops or finishes.";

/// The answer to Title from a person who edited the track but is not its
/// final editor (D-125: "not you", not "not yet").
pub const TITLE_NOT_YOU: &str = "Another person edits this track last, so only they can name it.";

/// The ask to one final editor when the queue stops or finishes (D-125). The
/// title is advisory, so the deadline is a last call before the reveal. After
/// the window has passed, the host may publish and the name can still change
/// until the reveal (D-126).
pub fn queue_title_ask(turn: TurnName, due_at: i64, stopped: bool, passed: bool) -> String {
    let start = if stopped {
        "The host stopped the queue."
    } else {
        "The queue has finished."
    };
    if passed {
        return format!(
            "{start} Your edit is the last one on {}. The title window has passed, so the host may publish. You can still name it until the reveal.",
            turn.your()
        );
    }
    format!(
        "{start} Your edit is the last one on {}. Press Name the track before <t:{due_at}:f> so the album can name it.",
        turn.your()
    )
}

/// The title ask while the event is paused. The resume moves the stored
/// deadline, so the pause copy names no absolute time (D-126).
pub fn queue_title_ask_paused(turn: TurnName, stopped: bool) -> String {
    let start = if stopped {
        "The host stopped the queue."
    } else {
        "The queue has finished."
    };
    format!(
        "{start} Your edit is the last one on {}. The event is paused, so the title window moves with the resume. Press Name the track when you can, before the reveal.",
        turn.your()
    )
}

/// The DM to a person with an open turn when the host stops the queue
/// (D-125). The turn still finishes; the stop only ends new offers. `passed`
/// means the pause-shifted deadline is at or before the judgement clock, so
/// the message must not name it as a future time. `deadline` is `None` while
/// the event is paused: the resume moves the stored deadline, so the copy
/// names no absolute time (D-126).
pub fn queue_stopped_turn(
    turn: TurnName,
    status: swap_core::AssignmentStatus,
    deadline: Option<i64>,
    passed: bool,
) -> String {
    let Some(deadline) = deadline else {
        return match status {
            swap_core::AssignmentStatus::Offered if passed => format!(
                "The host stopped the queue. Your offer for {} stays open. The claim window has passed; the offer ends soon.",
                turn.your()
            ),
            swap_core::AssignmentStatus::Offered => format!(
                "The host stopped the queue. Your offer for {} stays open. Press Claim or Skip on the offer message. The claim window moves with the resume.",
                turn.your()
            ),
            swap_core::AssignmentStatus::Overdue => format!(
                "The host stopped the queue. {} is overdue; send the file as soon as you can. The host publishes after the open turns end. The deadline moves with the resume.",
                turn.your_start()
            ),
            _ => format!(
                "The host stopped the queue. Finish {} as soon as you can. The host publishes after the open turns end. The deadline moves with the resume.",
                turn.your()
            ),
        };
    };
    match status {
        swap_core::AssignmentStatus::Offered if passed => format!(
            "The host stopped the queue. Your offer for {} stays open. The claim window has passed; the offer ends soon.",
            turn.your()
        ),
        swap_core::AssignmentStatus::Offered => format!(
            "The host stopped the queue. Your offer for {} stays open. Claim or Skip on the offer message before <t:{deadline}:f>.",
            turn.your()
        ),
        swap_core::AssignmentStatus::Overdue => format!(
            "The host stopped the queue. {} is overdue; send the file as soon as you can. The host publishes after the open turns end.",
            turn.your_start()
        ),
        _ if passed => format!(
            "The host stopped the queue. Finish {} as soon as you can. The host publishes after the open turns end.",
            turn.your()
        ),
        _ => format!(
            "The host stopped the queue. Finish {} before <t:{deadline}:f>. The host publishes after the open turns end.",
            turn.your()
        ),
    }
}

/// The answer after a turn ended without an edit, such as an auto-skip or a
/// host miss (R6 participant S10). The file is not stored because the turn
/// ended, not because the person had no track.
pub fn turn_ended(turn: TurnName) -> String {
    format!(
        "{} ended without an edit, so this file was not stored. You do not need to send it. /swap status in the event server shows your turns.",
        turn.your_start()
    )
}

/// How a message names a stopped or finished queue (D-125). `running` is the
/// sentence for a queue that can still send an offer.
pub fn queue_phase_text(phase: crate::engine::QueuePhase, running: &'static str) -> &'static str {
    match phase {
        crate::engine::QueuePhase::Running => running,
        crate::engine::QueuePhase::Stopped => "The host stopped the queue. You get no more offers.",
        crate::engine::QueuePhase::Done => "The queue is finished. You get no more offers.",
    }
}

/// How many extensions one turn still allows, as one sentence. The ask and
/// the answer both name it, so a person never spends the last one unseen.
pub fn extension_budget(left: i64) -> String {
    match left {
        0 => "You have no extensions left for this track.".to_string(),
        1 => "You have 1 extension left for this track.".to_string(),
        count => format!("You have {count} extensions left for this track."),
    }
}

/// The confirmation before an extension. The first 6 hours of a claimed turn
/// are approved at once, so that ask does not say "ask the host". Both forms
/// name the amount and the extensions that remain.
pub fn extension_ask(turn: TurnName, left: i64, approved_at_once: bool) -> String {
    let budget = extension_budget(left);
    let track = turn.your();
    if approved_at_once {
        format!("Add 6 hours to {track}? The bot approves this at once. {budget}")
    } else {
        format!("Ask the host for 6 more hours for {track}? {budget}")
    }
}

/// The deadline tail of an extension approval (D-126). While the event is
/// paused, the resume moves the stored deadline and the resume DM names the
/// real time, so the approval names no absolute time (R10-1).
pub fn extension_window(due_at: i64, paused: bool) -> String {
    if paused {
        "The event is paused, so your new deadline moves with the resume. Send the edited file here when you can.".to_string()
    } else {
        format!("New deadline: <t:{due_at}:f>. Send the edited file here before then.")
    }
}

/// The host alert for an approved extension (D-126). The pause copy names no
/// time, for the same reason as [`extension_window`] (R10-1).
pub fn extension_window_host_alert(hours: i64, due_at: i64, paused: bool) -> String {
    if paused {
        format!(
            "A participant took {} for a track. The event is paused, so the new deadline moves with the resume.",
            crate::copy::more_hours(hours)
        )
    } else {
        format!(
            "A participant took {} for a track. The new deadline is <t:{due_at}:f>.",
            crate::copy::more_hours(hours)
        )
    }
}

/// The answer when a turn has no extension left. A deadline that has already
/// passed at the judgement clock is not a future action. While the event is
/// paused, the resume moves the stored deadline and the resume DM names the
/// real time, so the answer names no absolute time (R10-1).
pub(crate) fn no_more_extensions(
    turn: TurnName,
    due_at: i64,
    now: i64,
    clock: i64,
    paused: bool,
) -> String {
    let track = turn.your();
    let shift = (now - clock).max(0);
    if paused {
        return format!(
            "No more extensions for {track}. The event is paused, so the deadline moves with the resume. Send what you have when you can."
        );
    }
    if due_at > clock {
        format!(
            "No more extensions for {track}. Send what you have before <t:{}:f>.",
            due_at + shift
        )
    } else {
        format!(
            "No more extensions for {track}. The edit deadline has passed. Send what you have here."
        )
    }
}

/// What the swap is, in one line, for a person who has never heard of it.
/// The channel announcement and the pinned post start with it. The open
/// schedule is the one setting without participant anonymity (D-114).
pub fn about_line(open_schedule: bool) -> &'static str {
    if open_schedule {
        "A music swap: you send one short track, other people edit it, and you edit theirs."
    } else {
        "An anonymous music swap: you send one short track, other people edit it, and you edit theirs. Other participants do not see who made what until the reveal."
    }
}

/// The one rule about the file itself (D-108). The sample names and the
/// instrument names stay in the file, so the next person reads them. The pack
/// message states the rule; a join with no pack states it in the join DM.
/// "Names inside it" keeps the rule short and never hints at a pack review.
pub const NAME_RULE: &str =
    "Do not write your name in the file. The next person can read the names inside it.";

/// The join DM (MSW-251, D-087, D-104). When a pack is on its way, the pack
/// carries the one seed ask: the join DM names the seed format and size and
/// nothing asks twice. Without a pack, the join DM asks, names the tracker, and
/// gives the seed deadline. `seed_due` is the deadline of the open seed round.
/// The bot never promises a start time: the host closes joining (invariant 5).
/// Every arm ends with the three rules and the second-account rule.
pub fn join_invite(
    seed: &str,
    cap: &str,
    seed_due: Option<i64>,
    pack: bool,
    open_schedule: bool,
    seed_due_passed: bool,
) -> String {
    join_invite_for(
        seed,
        cap,
        seed_due,
        pack,
        open_schedule,
        seed_due_passed,
        false,
    )
}

/// The seed receipt start (D-113): the file name the person sent, no code.
pub fn seed_in(filename: &str) -> String {
    let name: String = filename.chars().filter(|c| *c != '`').collect();
    format!("Your seed is in: `{}`.", name.trim())
}

/// What happens after joining, one sentence per mode (S7). Every message that
/// says what comes next uses it, so the words never drift.
pub fn what_happens_next(queue_mode: bool) -> &'static str {
    if queue_mode {
        "When the host starts the queue, tracks start arriving in this chat one at a time."
    } else {
        "When Round 1 closes, the host shares out the tracks. Your Round 2 track arrives in this chat."
    }
}

/// The answer to `/swap join` from a person whose seed is already in (R4
/// participant S1). A `Seeded` person can still replace the seed before the
/// first deadline. A host-added seed (`replaceable` false) stays as it is.
pub fn seed_already_in(replace_until: Option<i64>, now: i64, queue_mode: bool) -> String {
    match replace_until.filter(|due| *due > now) {
        Some(due) => format!(
            "Your seed is in. A new file before <t:{due}:f> replaces it. {}",
            what_happens_next(queue_mode)
        ),
        None => format!("Your seed is in. {}", what_happens_next(queue_mode)),
    }
}

/// The facts that shape the answer to `/swap join` from a person already in
/// the event (D-124).
pub struct JoinPhase<'a> {
    pub state: swap_core::EventState,
    pub open_round: Option<&'a swap_db::EventRoundRecord>,
    pub queue: bool,
    /// D-125: the queue reads as running, stopped, or finished.
    pub queue_phase: Option<crate::engine::QueuePhase>,
    pub has_seed: bool,
    /// A `Seeded` person can replace the seed before the first deadline.
    pub replaceable: bool,
    /// A fill-in never sends a seed.
    pub may_seed: bool,
    /// A late seed waits for the host: asking for another is wrong.
    pub seed_pending: bool,
    /// The judgement clock: the pause start while the event is paused,
    /// otherwise `now`.
    pub now: i64,
    /// How far the pause has moved the stored deadlines. Zero when active.
    pub shift: i64,
}

/// The answer to `/swap join` from a person who is already in the event
/// (D-124). It names the real phase, never a phase from another state, and
/// points at the one screen that shows the person's turns.
pub fn joined_phase(phase: JoinPhase<'_>) -> String {
    let JoinPhase {
        state,
        open_round,
        queue,
        queue_phase,
        has_seed,
        replaceable,
        may_seed,
        seed_pending,
        now,
        shift,
    } = phase;
    let paused = state == swap_core::EventState::Paused;
    let shown = |due: i64| due + shift;
    let phase = match open_round {
        Some(round) if round.kind == swap_core::RoundKind::Seed => {
            let step = if queue { "Joining" } else { "Round 1" };
            if has_seed {
                let replace = round
                    .deadline_at
                    .filter(|_| replaceable)
                    .filter(|due| *due > now)
                    .map(|due| format!(" A new file before <t:{}:f> replaces it.", shown(due)))
                    .unwrap_or_default();
                format!("{step} is open. Your seed is in.{replace}")
            } else if !may_seed {
                format!("{step} is open.")
            } else {
                match round.deadline_at {
                    Some(due) if due <= now && seed_pending => {
                        format!("{step} is open. Your seed waits for the host.")
                    }
                    Some(due) if due <= now => format!(
                        "{step} is open. The {} passed, so a seed you send now waits for the host.",
                        first_deadline(queue)
                    ),
                    Some(due) => {
                        format!(
                            "{step} is open. Send one track file in this chat before <t:{}:f>.",
                            shown(due)
                        )
                    }
                    None => format!("{step} is open. Send one track file in this chat."),
                }
            }
        }
        Some(round) => format!("Round {} has arrived.", round.round_no),
        None => match state {
            swap_core::EventState::Draft if queue => "Joining has not opened yet.".to_string(),
            swap_core::EventState::Draft => "Round 1 has not opened yet.".to_string(),
            swap_core::EventState::ScheduleReview if queue => {
                "Joining is closed. The host starts the queue soon.".to_string()
            }
            swap_core::EventState::ScheduleReview => {
                let seed = if has_seed { " Your seed is in." } else { "" };
                format!("The host is building the schedule.{seed}")
            }
            swap_core::EventState::Active if queue => queue_phase_text(
                queue_phase.unwrap_or(crate::engine::QueuePhase::Running),
                "The queue is running.",
            )
            .to_string(),
            swap_core::EventState::Active => "No round is open now.".to_string(),
            swap_core::EventState::Paused if queue => queue_phase_text(
                queue_phase.unwrap_or(crate::engine::QueuePhase::Running),
                "The queue is paused now.",
            )
            .to_string(),
            swap_core::EventState::Paused => "The swap is paused between rounds now.".to_string(),
            _ => "You're in this event.".to_string(),
        },
    };
    // The phase already names a paused event, except when a seed round is
    // open during the pause.
    let paused_line = if paused && !phase.contains("paused") {
        " The swap is paused now."
    } else {
        ""
    };
    format!("You're in. {phase}{paused_line} /swap status in the event server shows your turns.")
}

/// The join DM with the event mode (S3). It starts with what the swap is,
/// then the one action and its time, then the short rules.
#[allow(clippy::fn_params_excessive_bools)]
pub fn join_invite_for(
    seed: &str,
    cap: &str,
    seed_due: Option<i64>,
    pack: bool,
    open_schedule: bool,
    seed_due_passed: bool,
    queue_mode: bool,
) -> String {
    let tracker = "Use a tracker such as OpenMPT (free, openmpt.org).";
    // D-130: the pack is its own message with the file, so the DM says where
    // to find it instead of promising a later arrival.
    let pack_line =
        "Your starter pack is in a separate message in this chat. It tells you what to make.";
    let deadline = first_deadline(queue_mode);
    // D-115: "seed" names the first track a person sends, defined here once.
    let action = match (pack, seed_due, seed_due_passed) {
        (true, Some(at), false) => format!(
            "{pack_line} Use it to make your first track, and send it before <t:{at}:f>. It must be {seed}."
        ),
        (true, Some(_), true) => format!(
            "{pack_line} The {deadline} passed, so a track you send now waits for the host. It must be {seed}."
        ),
        (true, None, _) => format!("{pack_line} It must be {seed}."),
        (false, Some(at), false) => format!(
            "Send one track file in this chat before <t:{at}:f>. This first track is your seed. It must be {seed}. {tracker}\n{NAME_RULE}"
        ),
        (false, Some(_), true) => format!(
            "The {deadline} passed. Send one track file in this chat; the host decides whether to add it. It must be {seed}. {tracker}\n{NAME_RULE}"
        ),
        (false, None, _) => {
            format!(
                "Send one track file in this chat. This first track is your seed. It must be {seed}. {tracker}\n{NAME_RULE}"
            )
        }
    };
    let cap = if cap.is_empty() {
        String::new()
    } else {
        format!(" {cap}")
    };
    // The starter pack message carries the link tip when there is a pack.
    let link_tip = if pack {
        String::new()
    } else {
        format!(" {LINK_TIP}")
    };
    format!(
        "You're in. {}\n{action} {}{link_tip}\n{}{cap}\n{}",
        about_line(open_schedule),
        drop_rule(queue_mode),
        what_happens_next(queue_mode),
        join_rules(open_schedule)
    )
}

/// The one line on links in the first messages and file asks (D-120, S3).
pub const LINK_TIP: &str =
    "A file too big to attach? Send a direct download link to it instead, alone in its message.";

/// The name of the first deadline (D-116): Round 1 in rounds mode, joining
/// in queue mode, which has no rounds.
pub fn first_deadline(queue: bool) -> &'static str {
    if queue {
        "joining deadline"
    } else {
        "Round 1 deadline"
    }
}

/// The D-117 drop rule in the first messages (R3 S1): a signup with no
/// track when the first step closes is not in the swap.
pub fn drop_rule(queue: bool) -> &'static str {
    if queue {
        "Without a track by the time joining closes, you are not in this swap."
    } else {
        "Without a track by the time Round 1 closes, you are not in this swap."
    }
}

/// The first step is closed, at the start of a sentence (D-116).
pub fn first_step_closed(queue: bool) -> &'static str {
    if queue {
        "Joining is closed"
    } else {
        "Round 1 is closed"
    }
}

/// The DM for a person who signs up before Round 1 opens (item 21). Every
/// DM starts with the event name (MSW-251), so the text does not repeat it.
/// Queue mode has no rounds, so it says joining (D-116).
pub fn early_signup(open_schedule: bool, queue: bool) -> String {
    let wait = if queue {
        "Joining has not opened yet. The bot tells you here when it opens."
    } else {
        "Round 1 has not started yet. The bot tells you here when it starts."
    };
    format!(
        "You're signed up. {wait} {}\n{}\n{}",
        drop_rule(queue),
        about_line(open_schedule),
        join_rules(open_schedule)
    )
}

/// The answer to a seed file before Round 1 opens (item 21).
pub fn seed_before_round_one(queue: bool) -> &'static str {
    if queue {
        "Joining has not opened yet, so the bot did not keep this file. The bot tells you here when joining opens. Send your track then."
    } else {
        "Round 1 has not started yet, so the bot did not keep this file. The bot tells you here when Round 1 starts. Send your track then."
    }
}

fn first_step_open(queue: bool) -> &'static str {
    if queue {
        "Joining is open."
    } else {
        "Round 1 has started."
    }
}

/// The one DM to an early signup when Round 1 opens with no pack (item 21).
pub fn round_one_started(due_at: i64, format_line: &str, queue: bool) -> String {
    let format_line = if format_line.is_empty() {
        String::new()
    } else {
        format!(" {format_line}")
    };
    format!(
        "{} Make one track and send it here before <t:{due_at}:F>.{format_line} {} {LINK_TIP}\n{NAME_RULE} Use a tracker such as OpenMPT (free, openmpt.org).",
        first_step_open(queue),
        drop_rule(queue)
    )
}

/// The start of the pack caption to an early signup when Round 1 opens.
pub fn round_one_started_pack(queue: bool) -> &'static str {
    first_step_open(queue)
}

/// The one DM to an early signup whose seed the host already added.
pub fn round_one_started_seeded(queue: bool) -> &'static str {
    if queue {
        "Joining is open. Your seed is already in, so you do not need to send anything now."
    } else {
        "Round 1 has started. Your seed is already in, so you do not need to send anything now."
    }
}

/// The one DM to a signup with no Round 1 track when Round 1 closes (D-117).
pub fn dropped_at_lock(queue: bool) -> &'static str {
    if queue {
        "Joining closed without your track, so you are not in this swap. Ask the host if you want to help."
    } else {
        "Round 1 closed without your track, so you are not in this swap. Ask the host if you want to help."
    }
}

/// The answer when the host does not take a seed. Queue mode has no rounds
/// (D-116, D-122), so the drop rule follows the event mode.
pub fn seed_not_added(queue: bool) -> &'static str {
    if queue {
        "The host did not add your seed. Without a track by the time joining closes, you are not in this swap. Ask the host if you think this is a mistake."
    } else {
        "The host did not add your seed. Without a Round 1 track you are not in the swap when Round 1 closes. Ask the host if you think this is a mistake."
    }
}

/// The three rules that every join-shaped DM states (D-104): the join DM, the
/// welcome of a person the host adds, and the late-seed receipt. One short
/// block, three sentences. It names nothing that the host can see.
pub fn join_rules(open_schedule: bool) -> &'static str {
    if open_schedule {
        "Three rules: this event uses the open schedule, so everyone can see who edits each track and can work out who made what. You never get the track you seeded. Your name appears in the credits at the end."
    } else {
        "Three rules: your name stays secret from other participants until the reveal. You never get the track you seeded. Your name appears in the credits at the end."
    }
}

/// The card hint for Step in (D-123). One line, next to the button.
pub const STEP_IN_HINT: &str = "Step in asks you first when a track needs an extra editor.";

/// `/swap join` when the participants are fixed (MSW-302). The host add is the
/// only way in, so the refusal names it.
pub fn join_refused_closed() -> &'static str {
    "There is no signup event open now. Ask the host to add you."
}

/// A seed DM with no event that takes a seed (MSW-302). The host add is the
/// only way in, so the refusal names it.
/// The answer to a file from a stranger while Round 1 has not opened (R4
/// participant S7): the join command works then.
pub fn join_first(queue: bool) -> &'static str {
    if queue {
        "Run /swap join in the server first. The bot tells you here when joining opens."
    } else {
        "Run /swap join in the server first. The bot tells you here when Round 1 starts."
    }
}

pub fn seed_refused_no_event() -> &'static str {
    "There is no active swap event for you. Ask the host to add you."
}

/// The one DM that a person the host adds as a fill-in gets (MSW-302). It names the role, forbids a seed, and undoes the seed
/// ask in a starter pack that arrived before the lock.
pub fn fill_in_notice() -> &'static str {
    "You are a fill-in. Do not send a seed; a track may arrive when no one else can take it. If your starter pack asks for a seed, ignore that."
}

/// The confirmation before a skip on the track card (D-107). It names the two
/// costs: the turn is gone, and unsent work is lost.
pub fn skip_confirm(turn: TurnName) -> String {
    // A queue hands the track back to itself, not to a person or a fill-in.
    let next = match turn {
        TurnName::Turn(_) => {
            "The track goes back to the queue, or stays out when the queue is stopped."
        }
        TurnName::Round(_) => "The track goes on to the next person, or a fill-in.",
    };
    format!(
        "Skip {}? You will not get it again. Work you have not sent is lost. {next}",
        turn.your()
    )
}

/// The answer to a left person's `/swap join` or `/swap status` (D-107, R7
/// participant S8). The leave receipt carries the button; a person who lost
/// it still reads the route back.
pub const LEFT_RESTORE: &str =
    "You left this swap. Ask the host to restore you with the button below.";

/// The restore route for a path that cannot attach the button, such as the
/// join message (D-107, R7 participant S8).
pub const LEFT_RESTORE_NO_BUTTON: &str = "You left this swap. Ask the host to restore you.";

/// The answer when a person asks the host to restore them, twice (D-107).
pub fn restore_asked() -> &'static str {
    "You asked the host to restore you. You get a message here if the host restores you."
}

/// A file size in MB, as the interface says it. The
/// participant compares it with the limit in the same sentence (MSW-200).
pub fn megabytes(bytes: u64) -> String {
    let value = bytes as f64 / (1024.0 * 1024.0);
    if (value - value.round()).abs() < 0.05 {
        format!("{} MB", value.round() as u64)
    } else {
        format!("{value:.1} MB")
    }
}

/// The seeded formats of the event as one list: ".it, .xm or .wav".
pub fn format_list(allowed: &[String]) -> String {
    let formats: Vec<String> = allowed
        .iter()
        .map(|extension| format!(".{}", extension.trim_start_matches('.')))
        .collect();
    match formats.split_last() {
        None => "a track file".to_string(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
    }
}

/// The one line on how to send a file in a private fallback thread (D-121,
/// D-122). The bot has no Message Content intent, so Discord shows it a thread
/// file, or one link alone in a message, only when the message mentions the
/// bot. `<@id>` shows as "@bot name".
pub fn thread_file_line(bot_id: Option<&str>) -> String {
    match bot_id {
        Some(id) => {
            format!("Send the file or the link alone in a message that mentions <@{id}>.")
        }
        None => "Send the file or the link alone in a message that mentions the bot.".to_string(),
    }
}

/// The one hint for a thread message in which the bot sees no file (D-121).
/// A message can mention the bot and still be unreadable when words surround
/// the file or the link, so the hint names both causes (R6 participant S9).
pub fn thread_file_hint(bot_id: Option<&str>) -> String {
    match bot_id {
        Some(id) => format!(
            "The bot did not see a file in that message. Send the file or the link alone in a message that mentions <@{id}>."
        ),
        None => {
            "The bot did not see a file in that message. Send the file or the link alone in a message that mentions the bot."
                .to_string()
        }
    }
}

/// The one hint a day for a DM with text and no file (D-122).
pub const DM_TEXT_HINT: &str =
    "I read files and buttons. Send your file, or press a button on your track card.";

/// Each refused-seed sentence names the fact and the one change to make
/// (MSW-200). The participant never reads a generic "not allowed". The bot
/// sends the message, so participant copy never names the host app.
// D-120: link refusals. Each one says what is wrong and how to fix it. None
// of them repeats the link.
pub const LINK_NOT_HTTPS: &str =
    "The bot takes only https links. Send an https link, or attach the file here.";
pub const LINK_DISCORD: &str =
    "That is a Discord file link. Attach the file to a message here instead.";
pub const LINK_PRIVATE: &str = "That link uses a bare address or points to a private network. Send a download link with a site name, or attach the file here.";
pub const LINK_REDIRECTS: &str = "That link sends the bot on through too many pages. Send the direct download link, or attach the file here.";
pub const LINK_WEB_PAGE: &str = "That link opens a web page, not a file. Send a direct download link, or attach the file here. For Dropbox, use a link that ends in dl=1.";
pub const LINK_FAILED: &str = "The bot could not download that link. Make sure that it opens without a login, or attach the file here.";

/// The short answer as soon as the bot starts a link download (S1).
pub const LINK_DOWNLOADING: &str = "Downloading your file…";

/// The answer to a second link while the first one still downloads.
pub const LINK_BUSY: &str =
    "The bot is still downloading your last link. Send the next one when it is done.";

/// A link that downloaded, but its bytes are not a type the event takes (S5).
pub fn link_unknown_type(allowed: &[String]) -> String {
    format!(
        "That file type cannot be used. Send {}, or attach the file here.",
        format_list(allowed)
    )
}

/// A link file over the event limit. The size is unknown before the
/// download stops, so the message names only the limit.
pub fn link_too_large(limit: u64) -> String {
    format!(
        "That file is larger than {}, the limit of this event. Send a smaller file, or ask the host to raise the limit.",
        megabytes(limit)
    )
}

pub fn seed_refused_too_large(size: u64, limit: u64) -> String {
    let limit = megabytes(limit);
    let mut size = megabytes(size);
    // A file a few bytes above the limit rounds to the limit. "20 MB ... up to
    // 20 MB" reads as a wrong refusal, so the sentence says which side it is on.
    if size == limit {
        size = format!("a little more than {limit}");
    }
    format!(
        "That file is {size}. This event takes up to {limit}. Send a smaller file, or ask the host to raise the limit."
    )
}

pub fn seed_refused_empty() -> String {
    "That file is empty. Export the track again and send the new file.".to_string()
}

/// The extension that the event takes, as one example. The old sentence
/// always said ".it", which is wrong for an event that takes only another
/// format (F3).
pub fn seed_refused_no_extension(allowed: &[String]) -> String {
    let hint = match allowed {
        [only] => format!(
            "Give it the extension this event takes, .{}.",
            only.trim_start_matches('.')
        ),
        [first, ..] => format!(
            "Give it the extension your tracker uses, such as .{}.",
            first.trim_start_matches('.')
        ),
        [] => "Give it the extension your tracker uses, such as .it.".to_string(),
    };
    format!("That file name has no extension. {hint}")
}

pub fn seed_refused_extension(extension: &str, allowed: &[String]) -> String {
    format!(
        "This event does not take .{} files. Send {} instead.",
        extension,
        format_list(allowed)
    )
}

pub fn seed_refused_unknown() -> String {
    "The bot does not know that file type. Export the track from your tracker again and send the new file."
        .to_string()
}

/// A name that disagrees with the content. When the content's format is not
/// one the event takes, a rename would cause a second refusal, so the export
/// leads and names the event's format (F3, F7).
pub fn seed_refused_mismatch(
    extension: &str,
    detected: &str,
    detected_extension: &str,
    allowed: &[String],
) -> String {
    let taken: Vec<&str> = allowed
        .iter()
        .map(|value| value.trim_start_matches('.'))
        .collect();
    if taken.contains(&detected_extension) {
        return format!(
            "The file content is {detected}, but the name ends in .{extension}. Export the track again as .{detected_extension}, or rename the file to .{detected_extension}."
        );
    }
    match taken.as_slice() {
        [only] => format!(
            "The file content is {detected}, but this event takes .{only}. Export the track again as .{only}."
        ),
        _ => format!(
            "The file content is {detected}, but this event takes {}. Export the track again in one of those formats.",
            format_list(allowed)
        ),
    }
}

pub fn seed_refused_name() -> String {
    "The bot cannot use that file name. Give the file a plain name, with no slash, and send it again."
        .to_string()
}

pub fn seed_refused_archive() -> String {
    "The bot could not open that zip. Send the track file itself, not a zip.".to_string()
}

pub fn seed_refused_unreadable() -> String {
    "The bot cannot read that file. Export the track again from your tracker and send it."
        .to_string()
}

pub fn seed_refused_tags() -> String {
    "The bot cannot remove the tags from that file. Export the track again and send it.".to_string()
}

pub fn seed_refused_audio() -> String {
    "The bot cannot check the audio in that file. Export it again and send the new file."
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restore_route_without_a_button_does_not_name_one() {
        assert!(LEFT_RESTORE.contains("button below"));
        assert!(!LEFT_RESTORE_NO_BUTTON.contains("button"));
    }

    #[test]
    fn a_future_deadline_names_one_time() {
        let text = no_more_extensions(
            TurnName::Round(3),
            1_764_412_800,
            1_764_400_000,
            1_764_400_000,
            false,
        );
        assert_eq!(
            text,
            "No more extensions for your Round 3 track. Send what you have before <t:1764412800:f>."
        );
        assert_eq!(text.matches("<t:").count(), 1);
    }

    #[test]
    fn a_paused_deadline_names_no_time() {
        let text = no_more_extensions(
            TurnName::Round(3),
            1_764_412_800,
            1_764_413_000,
            1_764_400_000,
            true,
        );
        assert!(!text.contains("<t:"), "{text}");
        assert!(text.contains("moves with the resume"), "{text}");
        assert!(!text.contains("deadline has passed"), "{text}");
    }

    #[test]
    fn a_past_deadline_says_it_passed() {
        let text = no_more_extensions(
            TurnName::Round(3),
            1_764_400_000,
            1_764_412_800,
            1_764_412_800,
            false,
        );
        assert_eq!(
            text,
            "No more extensions for your Round 3 track. The edit deadline has passed. Send what you have here."
        );
        assert!(!text.contains("<t:"));
    }

    #[test]
    fn a_size_that_rounds_to_the_limit_does_not_read_as_equal_to_it() {
        // One byte over: "That file is 20 MB. This event takes up to 20 MB."
        // reads as a wrong refusal.
        assert_eq!(
            seed_refused_too_large(20 * 1024 * 1024 + 1, 20 * 1024 * 1024),
            "That file is a little more than 20 MB. This event takes up to 20 MB. Send a smaller file, or ask the host to raise the limit."
        );
    }

    #[test]
    fn a_size_names_the_actual_value_the_limit_and_the_phone_lever() {
        assert_eq!(megabytes(9_961_472), "9.5 MB");
        assert_eq!(megabytes(8_388_608), "8 MB");
        assert_eq!(
            seed_refused_too_large(9_961_472, 8_388_608),
            "That file is 9.5 MB. This event takes up to 8 MB. Send a smaller file, or ask the host to raise the limit."
        );
    }

    // scenario: The join DM states the three rules
    #[test]
    fn the_join_rules_name_secrecy_no_own_track_and_the_credit() {
        let rules = join_rules(false);
        assert!(
            rules.contains("your name stays secret from other participants until the reveal"),
            "{rules}"
        );
        assert!(
            rules.contains("You never get the track you seeded."),
            "{rules}"
        );
        assert!(
            rules.contains("Your name appears in the credits at the end."),
            "{rules}"
        );
        // D-104: the block says nothing about what the host can see.
        assert!(!rules.to_lowercase().contains("host"), "{rules}");
        // The about line names the participants, never "nobody": the host
        // sees the mapping.
        assert!(
            !about_line(false).contains("Nobody sees"),
            "{}",
            about_line(false)
        );
        assert!(
            about_line(false).contains("Other participants do not see"),
            "{}",
            about_line(false)
        );
        // The rule lives in help, not in the join DM.
        let dm = join_invite("one track you made (.it)", "", None, false, false, false);
        assert!(!dm.contains("A second account"), "{dm}");
    }

    // scenario: A skip from the card asks before it burns the turn
    #[test]
    fn a_skip_confirm_names_the_burned_turn_and_the_lost_work() {
        let text = skip_confirm(TurnName::Turn(2));
        assert!(text.starts_with("Skip your turn 2?"), "{text}");
        assert!(text.contains("You will not get it again."), "{text}");
        assert!(!text.contains("burned"), "{text}");
        assert!(text.contains("Work you have not sent is lost."), "{text}");
    }

    // scenario: A join after the lock names the host add
    #[test]
    fn both_join_refusals_name_the_host_add() {
        for text in [join_refused_closed(), seed_refused_no_event()] {
            assert!(text.ends_with("Ask the host to add you."), "{text}");
        }
    }

    #[test]
    fn a_fill_in_is_told_not_to_send_a_seed_and_to_ignore_the_pack() {
        let text = fill_in_notice();
        assert!(text.starts_with("You are a fill-in."), "{text}");
        assert!(text.contains("Do not send a seed"), "{text}");
        assert!(text.contains("ignore that"), "{text}");
    }

    #[test]
    fn a_missing_extension_names_the_event_format() {
        assert_eq!(
            seed_refused_no_extension(&["xm".to_string()]),
            "That file name has no extension. Give it the extension this event takes, .xm."
        );
        assert_eq!(
            seed_refused_no_extension(&["it".to_string(), "xm".to_string()]),
            "That file name has no extension. Give it the extension your tracker uses, such as .it."
        );
    }

    #[test]
    fn a_mismatch_never_points_at_a_format_the_event_refuses() {
        // F3: a WAV named song.it in an .it-only event must not be told to
        // rename it to .wav, which the next refusal would refuse again.
        assert_eq!(
            seed_refused_mismatch("it", "a WAV audio file", "wav", &["it".to_string()]),
            "The file content is a WAV audio file, but this event takes .it. Export the track again as .it."
        );
        // The rename is the weaker fix, so the export comes first (F7).
        assert_eq!(
            seed_refused_mismatch(
                "it",
                "an XM module",
                "xm",
                &["it".to_string(), "xm".to_string()]
            ),
            "The file content is an XM module, but the name ends in .it. Export the track again as .xm, or rename the file to .xm."
        );
    }

    #[test]
    fn the_archive_refusal_names_what_the_bot_could_not_do() {
        assert_eq!(
            seed_refused_archive(),
            "The bot could not open that zip. Send the track file itself, not a zip."
        );
    }

    #[test]
    fn participant_refusals_name_the_bot_and_never_the_app() {
        let formats = ["it".to_string()];
        for text in [
            seed_refused_empty(),
            seed_refused_unknown(),
            seed_refused_mismatch("it", "an XM module", "xm", &formats),
            seed_refused_name(),
            seed_refused_archive(),
            seed_refused_unreadable(),
            seed_refused_tags(),
            seed_refused_audio(),
        ] {
            assert!(!text.contains("The app"), "{text}");
            assert!(!text.contains("the app"), "{text}");
        }
        assert!(seed_refused_unknown().starts_with("The bot "));
        assert!(seed_refused_name().starts_with("The bot "));
        assert!(seed_refused_archive().starts_with("The bot "));
    }

    #[test]
    fn an_extension_ask_names_the_amount_and_the_budget() {
        assert_eq!(
            extension_ask(TurnName::Round(3), 2, true),
            "Add 6 hours to your Round 3 track? The bot approves this at once. You have 2 extensions left for this track."
        );
        assert_eq!(
            extension_ask(TurnName::Round(3), 1, false),
            "Ask the host for 6 more hours for your Round 3 track? You have 1 extension left for this track."
        );
        assert_eq!(
            extension_budget(0),
            "You have no extensions left for this track."
        );
    }

    #[test]
    fn a_join_with_a_pack_leaves_the_one_seed_ask_to_the_pack() {
        let text = join_invite(
            "one track you made (.it, up to 8 MB)",
            "You will edit up to 3 tracks. Change that any time with /swap status.",
            Some(1_764_412_800),
            true,
            false,
            false,
        );
        // S3: what the swap is, then the one action with its time.
        assert!(
            text.starts_with(&format!("You're in. {}", about_line(false))),
            "{text}"
        );
        assert!(
            text.contains(
                "Your starter pack is in a separate message in this chat. It tells you what to make. Use it to make your first track, and send it before <t:1764412800:f>."
            ),
            "{text}"
        );
        assert!(text.contains(what_happens_next(false)), "{text}");
        assert!(!text.contains("A second account"), "{text}");
        assert!(text.contains(join_rules(false)), "{text}");
        assert!(
            text.contains("It must be one track you made (.it, up to 8 MB)."),
            "{text}"
        );
        // The pack owns the ask, so the join points at the pack and never
        // repeats "send your seed" (R7 participant S12).
        assert!(!text.contains("Send one track file"), "{text}");
        assert!(!text.contains("Send your first track"), "{text}");
        assert!(!text.contains("The pack asks for your seed"), "{text}");
        assert_eq!(text.matches("<t:").count(), 1, "{text}");
    }

    #[test]
    fn a_join_without_a_pack_states_the_name_rule_and_a_join_with_a_pack_leaves_it_to_the_pack() {
        let rule = "Do not write your name in the file.";
        for seed_due in [Some(1_764_412_800), None] {
            let asks = join_invite(
                "one track you made (.it, up to 8 MB)",
                "",
                seed_due,
                false,
                false,
                false,
            );
            assert_eq!(asks.matches(rule).count(), 1, "{asks}");
            let pack = join_invite(
                "one track you made (.it, up to 8 MB)",
                "",
                seed_due,
                true,
                false,
                false,
            );
            assert!(!pack.contains(rule), "{pack}");
        }
    }

    #[test]
    fn a_join_without_a_pack_asks_with_a_deadline_and_a_tracker() {
        let text = join_invite(
            "one track you made (.it, up to 8 MB)",
            "You will edit up to 3 tracks.",
            Some(1_764_412_800),
            false,
            false,
            false,
        );
        assert!(
            text.contains("Send one track file in this chat before <t:1764412800:f>."),
            "{text}"
        );
        assert!(text.contains("OpenMPT (free, openmpt.org)."), "{text}");
        assert_eq!(text.matches("<t:").count(), 1, "{text}");
    }

    #[test]
    fn a_join_after_the_deadline_says_the_seed_waits_for_the_host() {
        let text = join_invite(
            "one tracker module (up to 8 MB)",
            "You will edit up to 3 tracks.",
            Some(1_764_412_800),
            false,
            false,
            true,
        );
        assert!(text.contains("The Round 1 deadline passed."), "{text}");
        assert!(!text.contains("before <t:1764412800:f>"), "{text}");
        assert!(
            text.contains("the host decides whether to add it"),
            "{text}"
        );
    }

    #[test]
    fn a_join_before_the_deadline_opens_says_when_the_swap_starts() {
        let text = join_invite(
            "one tracker module (up to 8 MB)",
            "You will edit up to 3 tracks.",
            None,
            false,
            false,
            false,
        );
        assert!(!text.contains("<t:"), "{text}");
        assert!(text.contains("Send one track file in this chat."), "{text}");
    }

    // scenario: Queue mode names joining, never Round 1
    #[test]
    fn queue_copy_says_joining_and_rounds_copy_says_round_one() {
        let queue = [
            early_signup(false, true),
            seed_before_round_one(true).to_string(),
            round_one_started(1, "", true),
            round_one_started_seeded(true).to_string(),
            dropped_at_lock(true).to_string(),
            join_invite_for("x", "", Some(1), false, false, true, true),
        ];
        for text in &queue {
            assert!(!text.contains("Round 1"), "{text}");
            assert!(text.to_lowercase().contains("joining"), "{text}");
        }
        let rounds = [
            early_signup(false, false),
            seed_before_round_one(false).to_string(),
            round_one_started(1, "", false),
            round_one_started_seeded(false).to_string(),
            dropped_at_lock(false).to_string(),
            join_invite_for("x", "", Some(1), false, false, true, false),
        ];
        for text in &rounds {
            assert!(text.contains("Round 1"), "{text}");
        }
        for text in queue.iter().chain(&rounds) {
            assert!(!text.contains("seed deadline"), "{text}");
            assert!(!text.contains("seed round"), "{text}");
        }
    }

    // R3 S1: the first messages state the D-117 drop rule.
    // scenario: The first messages say that a signup with no track is dropped
    #[test]
    fn the_first_messages_state_the_drop_rule() {
        for queue in [false, true] {
            for text in [
                join_invite_for("x", "", Some(1), false, false, false, queue),
                join_invite_for("x", "", Some(1), true, false, false, queue),
                early_signup(false, queue),
                round_one_started(1, "", queue),
            ] {
                assert_eq!(text.matches(drop_rule(queue)).count(), 1, "{text}");
            }
        }
        assert!(drop_rule(false).contains("Round 1 closes"));
        assert!(drop_rule(true).contains("joining closes"));
    }

    // scenario: The first messages say that a direct download link works
    #[test]
    fn the_join_and_round_one_messages_name_the_link_once() {
        for text in [
            join_invite_for("x", "", Some(1), false, false, false, false),
            join_invite_for("x", "", Some(1), false, false, false, true),
            round_one_started(1, "", false),
        ] {
            assert_eq!(text.matches(LINK_TIP).count(), 1, "{text}");
        }
        // With a pack, the pack message owns the tip.
        let with_pack = join_invite_for("x", "", Some(1), true, false, false, false);
        assert_eq!(with_pack.matches(LINK_TIP).count(), 0, "{with_pack}");
    }

    #[test]
    fn a_turn_name_never_holds_a_code() {
        assert_eq!(TurnName::Round(3).your(), "your Round 3 track");
        assert_eq!(TurnName::Turn(2).your_start(), "Your turn 2");
        assert_eq!(TurnName::Round(1).short(), "R1");
    }

    // D-113: the delivered file name is safe and names no track code.
    // scenario: The starter pack arrives as the Round 1 file
    #[test]
    fn the_starter_pack_is_named_as_the_round_one_file() {
        assert_eq!(
            pack_file_name("Winter Swap", false, "Mira", "my pack v2.ZIP"),
            "Winter-Swap-R1-Mira.zip"
        );
        assert_eq!(
            pack_file_name("Winter Swap", false, "Åsa", "base.it"),
            "Winter-Swap-R1-Asa.it"
        );
        assert_eq!(
            pack_file_name("Winter Swap", true, "Mira", "base.xm"),
            "Winter-Swap-Pack-Mira.xm"
        );
        assert_eq!(
            pack_file_name("Swap", false, "?", "no extension"),
            "Swap-R1-You.zip"
        );
    }

    // scenario: A file name uses ASCII letters for the recipient name
    #[test]
    fn a_delivered_file_name_is_safe_for_every_system() {
        assert_eq!(
            delivered_file_name("Winter Swap 2026", TurnName::Round(3), "Mira", "it"),
            "Winter-Swap-2026-R3-Mira.it"
        );
        // D-122: transliterate to ASCII, and fall back to "You" when fewer
        // than 2 letters remain.
        assert_eq!(
            delivered_file_name("Swap / #1!", TurnName::Turn(2), "Åsa ö_x", ".xm"),
            "Swap-1-T2-Asa-o_x.xm"
        );
        assert_eq!(
            delivered_file_name("Swap", TurnName::Round(3), "Jürgen Ærø ßé ñ ç", "it"),
            "Swap-R3-Jurgen-AEro-sse-n-c.it"
        );
        assert_eq!(
            delivered_file_name("Swap", TurnName::Round(3), "李 X", "it"),
            "Swap-R3-You.it"
        );
        assert_eq!(
            delivered_file_name("  ", TurnName::Round(2), "???", "it"),
            "Swap-R2-You.it"
        );
    }

    #[test]
    fn a_pause_names_the_rounds_it_gives_up() {
        assert!(paused_text(&[]).starts_with("Paused. You get no new offers."));
        assert!(
            paused_text(&[3]).contains("you give up your planned turn in Round 3."),
            "{}",
            paused_text(&[3])
        );
        assert!(
            paused_text(&[3, 4, 5]).contains("planned turns in Round 3, Round 4 and Round 5."),
            "{}",
            paused_text(&[3, 4, 5])
        );
        assert!(away_text(10, 20).contains("<t:10:f> to <t:20:f>"));
        // R3 M4/D-126: before a plan the schedule rule stands.
        assert!(
            away_text(10, 20).contains("You get no turn in a round that overlaps these dates.")
        );
        assert!(!away_text(10, 20).contains("deadline"));
        assert!(away_rounds(&[4]).contains("no turn in Round 4,"));
        assert!(away_rounds(&[3, 5]).contains("no turn in Round 3 and Round 5,"));
    }

    #[test]
    fn a_removed_person_never_reads_a_leave_sentence() {
        let removed = crate::leave::REMOVED_REPLY;
        assert!(removed.contains("removed you"), "{removed}");
        assert!(
            removed.contains("Only the host can add you back"),
            "{removed}"
        );
        assert!(!removed.contains("You left"), "{removed}");
        let file = crate::leave::REMOVED_FILE_TEXT;
        assert!(file.contains("did not keep this file"), "{file}");
        assert!(!file.contains("You left"), "{file}");
    }

    // scenario: A file after a turn ended names the turn
    #[test]
    fn a_stopped_queue_says_what_it_stops() {
        assert_eq!(
            queue_phase_text(crate::engine::QueuePhase::Stopped, "The queue is running."),
            "The host stopped the queue. You get no more offers."
        );
        assert_eq!(
            queue_phase_text(crate::engine::QueuePhase::Done, "The queue is running."),
            "The queue is finished. You get no more offers."
        );
        let ask = queue_title_ask(TurnName::Turn(2), 100, true, false);
        assert!(
            ask.contains("Your edit is the last one on your turn 2"),
            "{ask}"
        );
        assert!(ask.contains("<t:100:f>"), "{ask}");
        let passed = queue_title_ask(TurnName::Turn(2), 100, true, true);
        assert!(passed.contains("The title window has passed"), "{passed}");
        assert!(!passed.contains("<t:100"), "{passed}");
        assert!(passed.contains("still name it"), "{passed}");
        let ended = turn_ended(TurnName::Turn(3));
        assert!(ended.contains("Your turn 3 ended"), "{ended}");
        assert!(!ended.contains("no active track"), "{ended}");
        let hint = thread_file_hint(Some("99"));
        assert!(
            hint.contains("Send the file or the link alone in a message that mentions <@99>."),
            "{hint}"
        );
        let stopped = joined_phase(JoinPhase {
            state: swap_core::EventState::Active,
            open_round: None,
            queue: true,
            queue_phase: Some(crate::engine::QueuePhase::Stopped),
            has_seed: true,
            replaceable: false,
            may_seed: true,
            seed_pending: false,
            now: 10,
            shift: 0,
        });
        assert!(stopped.contains("The host stopped the queue"), "{stopped}");
        assert!(!stopped.contains("queue is running"), "{stopped}");
        let done = joined_phase(JoinPhase {
            state: swap_core::EventState::Active,
            open_round: None,
            queue: true,
            queue_phase: Some(crate::engine::QueuePhase::Done),
            has_seed: true,
            replaceable: false,
            may_seed: true,
            seed_pending: false,
            now: 10,
            shift: 0,
        });
        assert!(done.contains("The queue is finished"), "{done}");
    }

    #[test]
    fn a_format_list_reads_as_one_sentence() {
        assert_eq!(format_list(&[]), "a track file");
        assert_eq!(format_list(&["it".to_string()]), ".it");
        assert_eq!(
            format_list(&["it".to_string(), "xm".to_string(), "wav".to_string()]),
            ".it, .xm or .wav"
        );
    }
}

#[cfg(test)]
mod turn_number_tests {
    use super::*;

    fn assignment(
        id: &str,
        status: swap_core::AssignmentStatus,
        claimed_at: Option<i64>,
    ) -> swap_db::AssignmentRecord {
        swap_db::AssignmentRecord {
            id: id.to_string(),
            event_id: "evt-1".to_string(),
            track_code: format!("T-{id}"),
            participant_id: "u-1".to_string(),
            round: 0,
            status,
            offered_at: 1,
            claimed_at,
            due_at: None,
            submitted_at: None,
            created_at: 1,
            updated_at: 1,
            extension_secs: 0,
            claim_deadline_at: None,
            late_by_host: false,
        }
    }

    // D-113/R7 participant S10: a revoked turn does not consume a number.
    // scenario: A revoked queue turn does not change the turn numbers
    #[test]
    fn a_revoked_turn_does_not_consume_a_number() {
        let all = vec![
            assignment("a-revoked", swap_core::AssignmentStatus::Revoked, Some(10)),
            assignment("a-done", swap_core::AssignmentStatus::Submitted, Some(20)),
            assignment("a-open", swap_core::AssignmentStatus::Claimed, Some(30)),
            assignment("a-offer", swap_core::AssignmentStatus::Offered, None),
        ];
        assert_eq!(queue_turn_number(&all, &all[1]), Some(1));
        assert_eq!(queue_turn_number(&all, &all[2]), Some(2));
        assert_eq!(queue_turn_number(&all, &all[3]), Some(3));
        assert_eq!(queue_turn_number(&all, &all[0]), None);
    }
}
