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
pub fn extension_ask(track_code: &str, left: i64, approved_at_once: bool) -> String {
    let budget = extension_budget(left);
    if approved_at_once {
        format!("Add 6 hours to track {track_code}? The bot approves this at once. {budget}")
    } else {
        format!("Ask the host for 6 more hours for track {track_code}? {budget}")
    }
}

/// The answer when a turn has no extension left. A deadline that has already
/// passed is not a future action.
pub(crate) fn no_more_extensions(track_code: &str, due_at: i64, now: i64) -> String {
    if due_at > now {
        format!(
            "No more extensions for track {track_code}. Send what you have before <t:{due_at}:f>."
        )
    } else {
        format!(
            "No more extensions for track {track_code}. The edit deadline has passed. Send what you have here."
        )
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

/// The join DM with the event mode. An async event has no Round 2, so the
/// start sentence names the queue instead.
pub fn join_invite_for(
    seed: &str,
    cap: &str,
    seed_due: Option<i64>,
    pack: bool,
    open_schedule: bool,
    seed_due_passed: bool,
    async_mode: bool,
) -> String {
    let tracker = "Use a computer with a tracker (free: OpenMPT). Get OpenMPT at openmpt.org.";
    let start = if async_mode {
        "The host closes joining, then the queue opens."
    } else {
        "The host closes joining, builds the schedule, and opens Round 2."
    };
    let ask = match (pack, seed_due, seed_due_passed) {
        (true, Some(at), false) => format!(
            "You're in. Your starter pack arrives in this chat. Seeds are due <t:{at}:f>. {start} Your first offer arrives here. {cap}\nYour seed is {seed}. The pack tells you what to make and how to send it."
        ),
        (true, Some(_), true) => format!(
            "You're in. The seed deadline passed. A seed you send now waits for the host. {start} {cap}\nYour seed is {seed}. The pack tells you what to make and how to send it."
        ),
        (true, None, _) => format!(
            "You're in. Your starter pack arrives in this chat. {start} Your first offer arrives here. {cap}\nYour seed is {seed}. The pack tells you what to make and how to send it."
        ),
        (false, Some(at), false) => format!(
            "You're in. Send one track file in this DM before <t:{at}:f>. That file is your seed. It must be {seed}. {tracker} {cap}\n{NAME_RULE}"
        ),
        (false, Some(_), true) => format!(
            "You're in. The seed deadline passed. Send one track file in this DM; the host decides whether to add it. It must be {seed}. {tracker} {cap}\n{NAME_RULE}"
        ),
        (false, None, _) => format!(
            "You're in. Send one track file in this DM. That file is your seed. It must be {seed}. {tracker} {cap}\n{NAME_RULE}"
        ),
    };
    format!(
        "{ask}\nA person with no seed when joining closes can step in later.\n{}\n{}",
        join_rules(open_schedule),
        second_account_rule()
    )
}

/// The answer when the host does not take a seed.
pub(crate) const SEED_NOT_ADDED: &str = "The host did not add your seed. You stay signed up without a seed, so you can step in when no one else can take a track. Ask the host if you think this is a mistake.";

/// The three rules that every join-shaped DM states (D-104): the join DM, the
/// welcome of a person the host adds, and the late-seed receipt. One short
/// block, three sentences. It names nothing that the host can see.
pub fn join_rules(open_schedule: bool) -> &'static str {
    if open_schedule {
        "Three rules: seed owners, titles, and comments stay secret until the reveal. The open schedule shows which participant edits each track. You never get the track you seeded, and your name appears in the credits at the end."
    } else {
        "Three rules: your name stays secret until the reveal. You never get the track you seeded. Your name appears in the credits at the end."
    }
}

/// The second-account rule in every join-shaped DM (MSW-302). The join card in
/// the channel says the same sentence, so a person who joins from the DM alone
/// reads it too.
pub fn second_account_rule() -> &'static str {
    "A second account counts as you only after the host links it."
}

/// `/swap join` when the participants are fixed (MSW-302). The host add is the
/// only way in, so the refusal names it.
pub fn join_refused_closed() -> &'static str {
    "There is no signup event open now. Ask the host to add you."
}

/// A seed DM with no event that takes a seed (MSW-302). The host add is the
/// only way in, so the refusal names it.
pub fn seed_refused_no_event() -> &'static str {
    "There is no active swap event for you. Ask the host to add you."
}

/// The one DM that a person who became a fill-in gets at the lock and at the
/// host add (MSW-302). It names the role, forbids a seed, and undoes the seed
/// ask in a starter pack that arrived before the lock.
pub fn fill_in_notice() -> &'static str {
    "You are a fill-in. Do not send a seed; a track may arrive when no one else can take it. If your starter pack asks for a seed, ignore that."
}

/// The confirmation before a skip on the track card (D-107). It names the two
/// costs: the turn is gone, and unsent work is lost.
pub fn skip_confirm(track_code: &str) -> String {
    format!("Skip track {track_code}? Your turn is burned. Work you have not sent is lost.")
}

/// The answer when a person asks the host to restore them, twice (D-107).
pub fn restore_asked() -> &'static str {
    "You asked the host to restore you. You get a message here when the host decides."
}

/// The DM after one missed offer under the strike and cooldown preset
/// (MSW-299). It names the strike and its 24 h cost, then the way back.
pub fn offer_expired_cooldown(until: i64) -> String {
    format!(
        "Your offer expired. A missed offer is a strike: your next offer can come <t:{until}:R>, 24 hours from now. The Claim and Skip buttons in the old offer do nothing."
    )
}

/// The DM after a second missed offer pauses the person (MSW-299). The way
/// back is the participant's own command, not a host action.
pub fn offer_expired_paused() -> &'static str {
    "Your offer expired. That is the second strike, so your offers are paused. Press Resume on your track card, or open /swap status and press Resume."
}

/// The DM when the host decides what happens after a missed offer (MSW-299).
/// The copy does not promise an automatic next offer, because a person holds
/// the next step.
pub fn offer_expired_host_decides(track_code: &str) -> String {
    format!(
        "Your offer for track {track_code} expired. The host's expiry rule decides what happens next. Type /swap status to read your state."
    )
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

/// Each refused-seed sentence names the fact and the one change to make
/// (MSW-200). The participant never reads a generic "not allowed". The bot
/// sends the message, so participant copy never names the host app.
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
    fn a_future_deadline_names_one_time() {
        let text = no_more_extensions("S7F3A", 1_764_412_800, 1_764_400_000);
        assert_eq!(
            text,
            "No more extensions for track S7F3A. Send what you have before <t:1764412800:f>."
        );
        assert_eq!(text.matches("<t:").count(), 1);
    }

    #[test]
    fn a_past_deadline_says_it_passed() {
        let text = no_more_extensions("S7F3A", 1_764_400_000, 1_764_412_800);
        assert_eq!(
            text,
            "No more extensions for track S7F3A. The edit deadline has passed. Send what you have here."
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
            rules.contains("your name stays secret until the reveal"),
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
        assert!(
            second_account_rule().contains("the host links it"),
            "{}",
            second_account_rule()
        );
    }

    // scenario: A missed offer names the strike and its cost
    #[test]
    fn a_strike_names_the_cost_and_the_button_that_no_longer_works() {
        let text = offer_expired_cooldown(1_764_412_800);
        assert!(text.contains("strike"), "{text}");
        assert!(text.contains("24 hours"), "{text}");
        assert!(text.contains("<t:1764412800:R>"), "{text}");
        assert!(text.contains("do nothing"), "{text}");
        assert!(offer_expired_paused().contains("/swap status"));
        assert!(!offer_expired_paused().contains("the host resumes you"));
        assert_eq!(
            offer_expired_host_decides("S7F3A"),
            "Your offer for track S7F3A expired. The host's expiry rule decides what happens next. Type /swap status to read your state."
        );
    }

    // scenario: A skip from the card asks before it burns the turn
    #[test]
    fn a_skip_confirm_names_the_burned_turn_and_the_lost_work() {
        let text = skip_confirm("S7F3A");
        assert!(text.starts_with("Skip track S7F3A?"), "{text}");
        assert!(text.contains("turn is burned"), "{text}");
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
            extension_ask("S7F3A", 2, true),
            "Add 6 hours to track S7F3A? The bot approves this at once. You have 2 extensions left for this track."
        );
        assert_eq!(
            extension_ask("S7F3A", 1, false),
            "Ask the host for 6 more hours for track S7F3A? You have 1 extension left for this track."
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
        assert!(
            text.contains(
                "Seeds are due <t:1764412800:f>. The host closes joining, builds the schedule, and opens Round 2."
            ),
            "{text}"
        );
        assert!(text.ends_with(second_account_rule()), "{text}");
        assert!(text.contains(join_rules(false)), "{text}");
        assert!(
            text.contains("Your seed is one track you made (.it, up to 8 MB)."),
            "{text}"
        );
        // The pack owns the ask, so the join never asks a second time.
        assert!(!text.contains("Send one track file"), "{text}");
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
            text.contains("Send one track file in this DM before <t:1764412800:f>."),
            "{text}"
        );
        assert!(text.contains("Get OpenMPT at openmpt.org."), "{text}");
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
        assert!(text.contains("The seed deadline passed."), "{text}");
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
        assert!(text.contains("Send one track file in this DM."), "{text}");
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
