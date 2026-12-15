//! Participant choices without typed parameters (D-086).
//!
//! No slash command takes an option. The bot offers every choice as buttons,
//! one step at a time, and free text as a modal with one field. This module
//! builds those buttons and stores the claim cap. D-117 removed the
//! participant timezone and quiet hours: Discord timestamps show local time.

use swap_core::{EventState, Membership};
use swap_db::{AuditRepo, Db, EventRepo, ParticipantRepo};
use swap_discord::{Action, Button, ButtonStyle, CustomId, ModalRequest, SelectMenu, SelectOption};

use crate::engine::EngineError;
use crate::settings::{EventSettings, Mode};

/// The largest claim cap a participant can pick.
pub const MAX_TRACKS: u32 = 20;

/// The field of the claim cap modal.
pub const LIMIT_FIELD: &str = "tracks";

/// The token of the "Other number…" choice.
const OTHER: &str = "other";

/// The token that shows the claim cap picker.
const OPEN: &str = "open";

/// A choice token names its participant: `<user>_<value>`. An empty value
/// shows the choice. A press by another member changes nothing, also in a
/// private-thread fallback that other members can see.
pub(crate) fn owned(user_id: &str, value: &str) -> String {
    format!("{user_id}_{value}")
}

/// The participant and the value of a choice token.
pub fn split_owner(token: &str) -> Option<(&str, &str)> {
    token
        .rsplit_once('_')
        .filter(|(owner, _)| !owner.is_empty())
}

/// The smallest claim cap. A strict event needs one track per round.
pub fn minimum_tracks(settings: &EventSettings) -> u32 {
    let strict = settings.handoff_policy.as_deref() != Some("Flexible");
    match settings.rounds {
        Some(rounds) if strict => rounds.clamp(1, MAX_TRACKS),
        _ => 1,
    }
}

/// The largest claim cap that the plan can use. A person cannot edit more
/// tracks than the event has rounds.
pub fn maximum_tracks(settings: &EventSettings) -> u32 {
    settings
        .rounds
        .map(|rounds| rounds.clamp(1, MAX_TRACKS))
        .unwrap_or(MAX_TRACKS)
}

/// True when the participant picks a claim cap. In queue mode the host
/// sets it.
pub fn picks_tracks(settings: &EventSettings) -> bool {
    settings.mode != Mode::Queue
}

/// The cap that a join DM names (D-125). A queue names its claim cap when
/// the host set one. Without a queue cap the number follows the tracks that
/// arrive, so no fixed number exists at join time. Rounds mode names the
/// largest cap that the plan can use.
pub fn join_cap(settings: &EventSettings, tracks: usize) -> Option<u32> {
    if settings.mode == Mode::Queue {
        match settings.queue_claims_per_participant {
            Some(cap) => Some(cap),
            None => (tracks >= 2).then(|| (tracks - 1) as u32),
        }
    } else {
        Some(maximum_tracks(settings))
    }
}

/// The claim cap that a queue applies now (D-125). A late seed can claim one
/// more, so this is the base cap.
pub fn queue_claim_cap(settings: &EventSettings, tracks: usize) -> Option<u32> {
    match settings.queue_claims_per_participant {
        Some(cap) => Some(cap),
        None => (tracks >= 2).then(|| (tracks - 1) as u32),
    }
}

fn button(
    event_id: &str,
    action: Action,
    token: Option<String>,
    label: &str,
    style: ButtonStyle,
) -> Option<Button> {
    CustomId::new(event_id, action, token)
        .ok()
        .map(|custom_id| Button {
            custom_id: custom_id.to_string(),
            label: label.to_string(),
            style,
        })
}

/// The one limit control on the join DM and in `/swap status`. It opens the
/// picker; the join asks for no number (MSW-251).
pub fn change_limit_button(event_id: &str, user_id: &str) -> Vec<Button> {
    button(
        event_id,
        Action::Tracks,
        Some(owned(user_id, OPEN)),
        "Change limit",
        ButtonStyle::Secondary,
    )
    .into_iter()
    .collect()
}

/// True when the range is too wide for five buttons. Discord allows 25
/// options in a string select and five buttons in a row.
pub fn uses_limit_select(minimum: u32, maximum: u32) -> bool {
    maximum.saturating_sub(minimum) >= 5
}

/// The string select for the claim cap. Discord has no numeric select, so
/// each option is a numeric label with the number as its value.
pub fn limit_select(
    event_id: &str,
    user_id: &str,
    minimum: u32,
    maximum: u32,
) -> Option<SelectMenu> {
    if !uses_limit_select(minimum, maximum) {
        return None;
    }
    let custom_id = CustomId::new(event_id, Action::Tracks, Some(owned(user_id, "pick"))).ok()?;
    let maximum = maximum.clamp(minimum, MAX_TRACKS);
    Some(SelectMenu {
        custom_id: custom_id.to_string(),
        placeholder: format!("Pick from {minimum} to {maximum} tracks"),
        options: (minimum..=maximum)
            .take(25)
            .map(|count| SelectOption {
                label: count.to_string(),
                value: count.to_string(),
            })
            .collect(),
    })
}

/// The Other number button that opens the claim cap modal.
fn other_button(event_id: &str, user_id: &str) -> Option<Button> {
    button(
        event_id,
        Action::Tracks,
        Some(owned(user_id, OTHER)),
        "Other number…",
        ButtonStyle::Secondary,
    )
}

/// The claim cap picker: a select for a wide range, or one button per
/// number for a narrow range. Both carry the Other number button.
pub fn limit_picker(
    event_id: &str,
    user_id: &str,
    minimum: u32,
    maximum: u32,
) -> (Vec<Button>, Vec<SelectMenu>) {
    let maximum = maximum.clamp(minimum, MAX_TRACKS);
    let selects = limit_select(event_id, user_id, minimum, maximum)
        .into_iter()
        .collect();
    let mut buttons = if uses_limit_select(minimum, maximum) {
        Vec::new()
    } else {
        (minimum..=maximum)
            .filter_map(|count| {
                button(
                    event_id,
                    Action::Tracks,
                    Some(owned(user_id, &count.to_string())),
                    &count.to_string(),
                    ButtonStyle::Secondary,
                )
            })
            .collect()
    };
    buttons.extend(other_button(event_id, user_id));
    (buttons, selects)
}

/// The one-field modal for a number that the picker does not list.
pub fn limit_modal(custom_id: &str, minimum: u32, maximum: u32) -> ModalRequest {
    ModalRequest {
        custom_id: custom_id.to_string(),
        title: "Set your track limit".to_string(),
        field_id: LIMIT_FIELD.to_string(),
        label: format!("Tracks to edit ({minimum} to {maximum})"),
        max_length: 2,
        numeric: true,
        value: None,
        required: true,
    }
}

/// The one validation path for the claim cap: buttons, the select, and the
/// modal all call it. The answer is the count to store, or the copy to show.
/// A number below the minimum breaks full coverage, so the refusal names the
/// minimum and the reason.
pub fn parse_limit(raw: &str, minimum: u32, maximum: u32) -> Result<u32, String> {
    let maximum = maximum.clamp(minimum, MAX_TRACKS);
    let count = raw
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("Pick a whole number from {minimum} to {maximum}."))?;
    if count < minimum {
        return Err(if minimum > 1 {
            format!(
                "This event needs {minimum} rounds from everyone; the lowest limit is {minimum}."
            )
        } else {
            format!("Pick a whole number from {minimum} to {maximum}.")
        });
    }
    if count > maximum {
        return Err(format!("Pick a whole number from {minimum} to {maximum}."));
    }
    Ok(count)
}

/// The cap rule for a receipt. A queue with no host cap follows the tracks
/// that arrive, so it never says the host set the number.
pub fn claim_cap_rule(settings: &EventSettings) -> &'static str {
    if settings.mode == Mode::Queue && settings.queue_claims_per_participant.is_none() {
        "How many tracks you claim follows the tracks in the queue. A claim is one track you take when it is offered."
    } else {
        "The host sets how many tracks you claim. A claim is one track you take when it is offered."
    }
}

/// The sentence that says how many tracks the person will edit.
pub fn limit_confirmation(count: u32) -> String {
    let tracks = if count == 1 { "track" } else { "tracks" };
    format!("You will edit at most {count} {tracks}.")
}

/// The buttons under `/swap status`. The claim cap can change only before
/// the signups close. Both buttons edit the status DM in place. A paused person
/// gets Resume offers here, because a person with no track has no card
/// (D-132, MSW-299).
pub fn status_buttons(
    event_id: &str,
    user_id: &str,
    state: EventState,
    settings: &EventSettings,
    paused: bool,
) -> Vec<Button> {
    let open = matches!(state, EventState::Draft | EventState::Signup);
    let tracks =
        if open && picks_tracks(settings) && maximum_tracks(settings) > minimum_tracks(settings) {
            change_limit_button(event_id, user_id)
        } else {
            Vec::new()
        };
    let resume = paused
        .then(|| {
            button(
                event_id,
                Action::Resume,
                None,
                "Resume offers",
                ButtonStyle::Primary,
            )
        })
        .flatten();
    resume.into_iter().chain(tracks).collect()
}

/// The parts of an extension token: hours, turn, and the deadline it was for.
pub fn parse_extend_token(token: &str) -> Option<(i64, &str, i64)> {
    let mut parts = token.splitn(3, '-');
    let hours = parts.next()?.parse().ok()?;
    let assignment_id = parts.next()?;
    let due_at = parts.next()?.parse().ok()?;
    Some((hours, assignment_id, due_at))
}

/// Confirm and Cancel for the one extension ask.
pub fn extend_confirm_buttons(event_id: &str, assignment_id: &str, due_at: i64) -> Vec<Button> {
    let mut buttons = Vec::new();
    if let Ok(confirm) = CustomId::new(
        event_id,
        Action::ExtendConfirm,
        Some(format!("{assignment_id}-{due_at}")),
    ) {
        buttons.push(Button {
            custom_id: confirm.to_string(),
            label: "Confirm".to_string(),
            style: ButtonStyle::Primary,
        });
    }
    if let Ok(cancel) = CustomId::new(event_id, Action::ExtendCancel, None) {
        buttons.push(Button {
            custom_id: cancel.to_string(),
            label: "Cancel".to_string(),
            style: ButtonStyle::Secondary,
        });
    }
    buttons
}

/// The Extend button on a reminder or a track card. It asks before it sends
/// a request, so one tap cannot spend the turn's extension.
pub fn extend_ask_buttons(event_id: &str, assignment_id: &str, due_at: i64) -> Vec<Button> {
    button(
        event_id,
        Action::ExtendAsk,
        Some(format!("{assignment_id}-{due_at}")),
        "Extend",
        ButtonStyle::Secondary,
    )
    .into_iter()
    .collect()
}

/// The parts of an ask token: the turn and the deadline it was for.
pub fn parse_extend_ask_token(token: &str) -> Option<(&str, i64)> {
    let (assignment_id, due_at) = token.rsplit_once('-')?;
    Some((assignment_id, due_at.parse().ok()?))
}

/// The persistent card of the turn that a person holds. It names the track by
/// the turn, never by a code. The person sends the file in the chat, so the
/// card has no Submit button.
pub fn track_card_buttons(
    event_id: &str,
    assignment_id: &str,
    _track_code: &str,
    due_at: i64,
    paused: bool,
    can_extend: bool,
    queue: bool,
) -> Vec<Button> {
    let pause_label = if paused {
        "Resume offers"
    } else {
        "Pause offers"
    };
    let pause_action = if paused {
        Action::Resume
    } else {
        Action::Pause
    };
    [
        can_extend
            .then(|| {
                button(
                    event_id,
                    Action::ExtendAsk,
                    Some(format!("{assignment_id}-{due_at}")),
                    "Extend",
                    ButtonStyle::Primary,
                )
            })
            .flatten(),
        button(
            event_id,
            pause_action,
            None,
            pause_label,
            ButtonStyle::Secondary,
        ),
        // D-107: the card carries Skip too. The confirm comes first, so one
        // tap cannot burn the turn.
        button(
            event_id,
            Action::SkipAsk,
            Some(assignment_id.to_string()),
            "Skip",
            ButtonStyle::Secondary,
        ),
        button(
            event_id,
            Action::Leave,
            None,
            "Leave event",
            ButtonStyle::Secondary,
        ),
        // The owner keeps every card button (D-117). Title answers plainly
        // when it is too early to name the track.
        button(
            event_id,
            Action::Title,
            Some(assignment_id.to_string()),
            "Name the track",
            ButtonStyle::Secondary,
        ),
        // A queue never reads the step-in flag, so it shows no control.
        (!queue)
            .then(|| {
                button(
                    event_id,
                    Action::StepIn,
                    None,
                    "Step in",
                    ButtonStyle::Secondary,
                )
            })
            .flatten(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Show the Step in state on a card (D-123): "Stepped in" when the person
/// opted in, so the label says what a press does next time.
pub fn mark_step_in(buttons: &mut [Button], stepped_in: bool) {
    let step_in = Action::StepIn.as_str();
    for button in buttons
        .iter_mut()
        .filter(|button| button.custom_id.contains(step_in))
    {
        if stepped_in {
            button.label = "Stepped in".to_string();
            button.style = ButtonStyle::Primary;
        } else {
            button.label = "Step in".to_string();
            button.style = ButtonStyle::Secondary;
        }
    }
}

/// The card after the file is in. It keeps the title, the pause control, and
/// the explanation (R6 participant S8: a submitted person can still stop
/// offers). The Title token is the turn, never the code (D-113).
pub fn track_card_closed_buttons(
    event_id: &str,
    assignment_id: &str,
    paused: bool,
    queue: bool,
) -> Vec<Button> {
    let (pause_action, pause_label) = if paused {
        (Action::Resume, "Resume offers")
    } else {
        (Action::Pause, "Pause offers")
    };
    [
        button(
            event_id,
            pause_action,
            None,
            pause_label,
            ButtonStyle::Secondary,
        ),
        button(
            event_id,
            Action::Title,
            Some(assignment_id.to_string()),
            "Name the track",
            ButtonStyle::Primary,
        ),
        // A queue never reads the step-in flag, so it shows no control.
        (!queue)
            .then(|| {
                button(
                    event_id,
                    Action::StepIn,
                    None,
                    "Step in",
                    ButtonStyle::Secondary,
                )
            })
            .flatten(),
        button(
            event_id,
            Action::Leave,
            None,
            "Leave event",
            ButtonStyle::Secondary,
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// One "Name the track" button per waiting track. Each token is the person's
/// own turn on that track, never the code (D-113).
pub fn title_buttons(event_id: &str, turns: &[(String, crate::copy::TurnName)]) -> Vec<Button> {
    turns
        .iter()
        .filter_map(|(assignment_id, turn)| {
            let label = if turns.len() == 1 {
                "Name the track".to_string()
            } else {
                format!("Name {}", turn.your())
            };
            button(
                event_id,
                Action::Title,
                Some(assignment_id.clone()),
                &label,
                ButtonStyle::Primary,
            )
        })
        .collect()
}

/// The field of the title modal.
pub const TITLE_FIELD: &str = "title";

/// The one-field modal that names a track. Discord allows 45 characters. A
/// rename starts with the current title (D-125).
pub fn title_modal(
    custom_id: &str,
    turn: crate::copy::TurnName,
    value: Option<&str>,
) -> ModalRequest {
    ModalRequest {
        custom_id: custom_id.to_string(),
        title: format!("Name {}", turn.your()),
        field_id: TITLE_FIELD.to_string(),
        label: "Track title".to_string(),
        max_length: 80,
        numeric: false,
        value: value.map(str::to_string),
        required: true,
    }
}

fn member(
    db: &Db,
    event_id: &str,
    user_id: &str,
) -> Result<swap_db::ParticipantRecord, EngineError> {
    let participant = ParticipantRepo::get(db.conn(), event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    match participant.membership {
        Membership::Left => return Err(EngineError::ParticipantLeft),
        Membership::Removed => return Err(EngineError::ParticipantRemoved),
        _ => {}
    }
    Ok(participant)
}

/// Host sets a claim cap after the roster lock, when a strict plan is refused.
/// The participant path stays closed after the signups close.
pub fn set_claim_cap_by_host(
    db: &Db,
    event_id: &str,
    user_id: &str,
    count: u32,
    now: i64,
) -> Result<u32, EngineError> {
    apply_claim_cap(db, event_id, user_id, count, now, "Host", true)
}

/// Set the claim cap. It is allowed only before the signups close. The
/// same count again changes nothing.
pub fn set_participant_tracks(
    db: &Db,
    event_id: &str,
    user_id: &str,
    count: u32,
    now: i64,
) -> Result<u32, EngineError> {
    apply_claim_cap(db, event_id, user_id, count, now, "Participant", false)
}

fn apply_claim_cap(
    db: &Db,
    event_id: &str,
    user_id: &str,
    count: u32,
    now: i64,
    actor: &str,
    by_host: bool,
) -> Result<u32, EngineError> {
    let event = EventRepo::get(db.conn(), event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let allowed = matches!(event.state, EventState::Draft | EventState::Signup)
        || crate::engine::paused_signup_in(db.conn(), event_id, event.state)?
        || (by_host && event.state == EventState::ScheduleReview);
    if !allowed {
        return Err(EngineError::WrongEventState {
            action: "claim cap",
            state: event.state,
            expected: if by_host {
                "draft, signup, or schedule review"
            } else {
                "draft or signup"
            },
        });
    }
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let count = count.clamp(minimum_tracks(&settings), MAX_TRACKS);
    let mut participant = member(db, event_id, user_id)?;
    if participant.max_handoffs != count {
        let before = participant.max_handoffs;
        participant.max_handoffs = count;
        participant.updated_at = now;
        ParticipantRepo::upsert(db.conn(), &participant)?;
        AuditRepo::insert(
            db.conn(),
            event_id,
            now,
            actor,
            "Claim cap set",
            None,
            &serde_json::json!({
                "claimCap": count,
                "changes": [{ "label": "Claim cap", "before": before, "after": count }],
            })
            .to_string(),
        )?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    // scenario: A submitted card keeps the pause control
    // scenario: The Step in label shows the opt-in state
    #[test]
    fn the_step_in_label_shows_the_state() {
        let mut buttons = track_card_closed_buttons("evt", "a-1", false, false);
        mark_step_in(&mut buttons, true);
        let labels: Vec<&str> = buttons.iter().map(|button| button.label.as_str()).collect();
        assert!(labels.contains(&"Stepped in"), "{labels:?}");
        assert!(labels.contains(&"Name the track"), "{labels:?}");
        assert!(labels.contains(&"Pause offers"), "{labels:?}");
        mark_step_in(&mut buttons, false);
        assert!(buttons.iter().any(|button| button.label == "Step in"));
    }

    #[test]
    fn a_queue_card_has_no_step_in() {
        for buttons in [
            track_card_buttons("evt", "a-1", "T", 0, false, true, true),
            track_card_closed_buttons("evt", "a-1", false, true),
        ] {
            let labels: Vec<&str> = buttons.iter().map(|button| button.label.as_str()).collect();
            assert!(!labels.contains(&"Step in"), "{labels:?}");
        }
    }

    #[test]
    fn a_choice_token_names_its_owner() {
        assert_eq!(split_owner("user-09_eu"), Some(("user-09", "eu")));
        assert_eq!(split_owner("123_"), Some(("123", "")));
        assert_eq!(split_owner("_eu"), None);
    }

    #[test]
    fn an_extend_token_round_trips_and_fits_a_custom_id() {
        // An old message can still carry the legacy token.
        let custom_id = CustomId::new(
            "evt-1",
            Action::Extend,
            Some("12-a0123456789abcdef-1764412800".to_string()),
        )
        .unwrap();
        assert!(custom_id.to_string().len() <= 100);
        assert_eq!(
            parse_extend_token(custom_id.token().unwrap()),
            Some((12, "a0123456789abcdef", 1_764_412_800))
        );
    }
}
