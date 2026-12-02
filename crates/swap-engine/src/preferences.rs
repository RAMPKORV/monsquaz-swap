//! Participant choices without typed parameters (D-086).
//!
//! No slash command takes an option. The bot offers every choice as buttons,
//! one step at a time, and free text as a modal with one field. This module
//! builds those buttons and stores the claim cap and the timezone.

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

/// Regions for the timezone step: token and label.
const REGIONS: &[(&str, &str)] = &[
    ("eu", "Europe"),
    ("am", "Americas"),
    ("ap", "Asia/Pacific"),
    ("af", "Africa/Middle East"),
];

/// Common IANA zones per region, at most 25 each: region, zone, label.
const ZONES: &[(&str, &str, &str)] = &[
    ("eu", "Europe/London", "London"),
    ("eu", "Europe/Dublin", "Dublin"),
    ("eu", "Europe/Lisbon", "Lisbon"),
    ("eu", "Europe/Paris", "Paris"),
    ("eu", "Europe/Brussels", "Brussels"),
    ("eu", "Europe/Amsterdam", "Amsterdam"),
    ("eu", "Europe/Berlin", "Berlin"),
    ("eu", "Europe/Zurich", "Zurich"),
    ("eu", "Europe/Madrid", "Madrid"),
    ("eu", "Europe/Rome", "Rome"),
    ("eu", "Europe/Vienna", "Vienna"),
    ("eu", "Europe/Prague", "Prague"),
    ("eu", "Europe/Warsaw", "Warsaw"),
    ("eu", "Europe/Copenhagen", "Copenhagen"),
    ("eu", "Europe/Oslo", "Oslo"),
    ("eu", "Europe/Stockholm", "Stockholm"),
    ("eu", "Europe/Helsinki", "Helsinki"),
    ("eu", "Europe/Athens", "Athens"),
    ("eu", "Europe/Bucharest", "Bucharest"),
    ("eu", "Europe/Kyiv", "Kyiv"),
    ("eu", "Europe/Istanbul", "Istanbul"),
    ("eu", "Europe/Moscow", "Moscow"),
    ("am", "America/New_York", "New York"),
    ("am", "America/Toronto", "Toronto"),
    ("am", "America/Chicago", "Chicago"),
    ("am", "America/Denver", "Denver"),
    ("am", "America/Phoenix", "Phoenix"),
    ("am", "America/Los_Angeles", "Los Angeles"),
    ("am", "America/Vancouver", "Vancouver"),
    ("am", "America/Anchorage", "Anchorage"),
    ("am", "Pacific/Honolulu", "Honolulu"),
    ("am", "America/Halifax", "Halifax"),
    ("am", "America/St_Johns", "St. John's"),
    ("am", "America/Mexico_City", "Mexico City"),
    ("am", "America/Bogota", "Bogotá"),
    ("am", "America/Lima", "Lima"),
    ("am", "America/Caracas", "Caracas"),
    ("am", "America/Santiago", "Santiago"),
    ("am", "America/Argentina/Buenos_Aires", "Buenos Aires"),
    ("am", "America/Sao_Paulo", "São Paulo"),
    ("ap", "Asia/Karachi", "Karachi"),
    ("ap", "Asia/Kolkata", "India"),
    ("ap", "Asia/Dhaka", "Dhaka"),
    ("ap", "Asia/Bangkok", "Bangkok"),
    ("ap", "Asia/Jakarta", "Jakarta"),
    ("ap", "Asia/Singapore", "Singapore"),
    ("ap", "Asia/Hong_Kong", "Hong Kong"),
    ("ap", "Asia/Shanghai", "China"),
    ("ap", "Asia/Taipei", "Taipei"),
    ("ap", "Asia/Manila", "Manila"),
    ("ap", "Asia/Seoul", "Seoul"),
    ("ap", "Asia/Tokyo", "Tokyo"),
    ("ap", "Australia/Perth", "Perth"),
    ("ap", "Australia/Adelaide", "Adelaide"),
    ("ap", "Australia/Brisbane", "Brisbane"),
    ("ap", "Australia/Sydney", "Sydney"),
    ("ap", "Pacific/Auckland", "Auckland"),
    ("af", "Africa/Casablanca", "Casablanca"),
    ("af", "Africa/Lagos", "Lagos"),
    ("af", "Africa/Cairo", "Cairo"),
    ("af", "Africa/Johannesburg", "Johannesburg"),
    ("af", "Africa/Nairobi", "Nairobi"),
    ("af", "Asia/Jerusalem", "Jerusalem"),
    ("af", "Asia/Baghdad", "Baghdad"),
    ("af", "Asia/Riyadh", "Riyadh"),
    ("af", "Asia/Tehran", "Tehran"),
    ("af", "Asia/Dubai", "Dubai"),
];

/// The token of the Skip button in the timezone step.
const SKIP: &str = "skip";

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

/// True when the participant picks a claim cap. In async mode the host
/// sets it.
pub fn picks_tracks(settings: &EventSettings) -> bool {
    settings.mode != Mode::Async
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
        title: "Set your claim cap".to_string(),
        field_id: LIMIT_FIELD.to_string(),
        label: format!("Tracks to edit ({minimum} to {maximum})"),
        max_length: 2,
        numeric: true,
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

/// The sentence that says how many tracks the person will edit.
pub fn limit_confirmation(count: u32) -> String {
    format!("You will edit at most {count} tracks.")
}

/// The region step: one button per region, and Skip.
pub fn region_buttons(event_id: &str, user_id: &str) -> Vec<Button> {
    REGIONS
        .iter()
        .filter_map(|(token, label)| {
            button(
                event_id,
                Action::Region,
                Some(owned(user_id, token)),
                label,
                ButtonStyle::Secondary,
            )
        })
        .chain(button(
            event_id,
            Action::Zone,
            Some(owned(user_id, SKIP)),
            "Skip",
            ButtonStyle::Secondary,
        ))
        .collect()
}

/// The zone step for one region. `None` for an unknown region.
pub fn zone_buttons(event_id: &str, user_id: &str, region: &str) -> Option<Vec<Button>> {
    REGIONS.iter().any(|(token, _)| *token == region).then(|| {
        ZONES
            .iter()
            .enumerate()
            .filter(|(_, (zone_region, _, _))| *zone_region == region)
            .filter_map(|(index, (_, _, label))| {
                button(
                    event_id,
                    Action::Zone,
                    Some(owned(user_id, &index.to_string())),
                    label,
                    ButtonStyle::Secondary,
                )
            })
            .collect()
    })
}

/// What a Zone button chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneChoice {
    Skip,
    Zone(&'static str),
}

/// The choice that a Zone button names. `None` for an unknown token.
pub fn zone_for_token(token: &str) -> Option<ZoneChoice> {
    if token == SKIP {
        return Some(ZoneChoice::Skip);
    }
    token
        .parse::<usize>()
        .ok()
        .and_then(|index| ZONES.get(index))
        .map(|(_, zone, _)| ZoneChoice::Zone(zone))
}

/// The buttons under `/swap status`. The claim cap can change only before
/// the signups close. Both buttons edit the status DM in place. A paused person
/// gets Resume here, because a person with no track has no card (MSW-299).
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
                "Resume",
                ButtonStyle::Primary,
            )
        })
        .flatten();
    resume
        .into_iter()
        .chain(tracks)
        .chain(button(
            event_id,
            Action::Region,
            Some(owned(user_id, "")),
            "Change timezone",
            ButtonStyle::Secondary,
        ))
        .collect()
}

/// The extension buttons for one turn. The token binds the press to the
/// turn and its current deadline, so a second press does nothing.
pub fn extend_buttons(event_id: &str, assignment_id: &str, due_at: i64) -> Vec<Button> {
    [
        (1, "1 more hour"),
        (6, "6 more hours"),
        (12, "12 more hours"),
    ]
    .into_iter()
    .filter_map(|(hours, label)| {
        button(
            event_id,
            Action::Extend,
            Some(format!("{hours}-{assignment_id}-{due_at}")),
            label,
            ButtonStyle::Secondary,
        )
    })
    .collect()
}

/// The parts of an extension token: hours, turn, and the deadline it was for.
pub fn parse_extend_token(token: &str) -> Option<(i64, &str, i64)> {
    let mut parts = token.splitn(3, '-');
    let hours = parts.next()?.parse().ok()?;
    let assignment_id = parts.next()?;
    let due_at = parts.next()?.parse().ok()?;
    Some((hours, assignment_id, due_at))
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
/// its title, not its code, and keeps every control in one place.
pub fn track_card_buttons(
    event_id: &str,
    assignment_id: &str,
    track_code: &str,
    due_at: i64,
    paused: bool,
    can_extend: bool,
) -> Vec<Button> {
    let pause_label = if paused { "Resume" } else { "Pause" };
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
        // tap cannot burn the turn. The sixth button starts a second row.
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
            "Leave",
            ButtonStyle::Secondary,
        ),
        button(
            event_id,
            Action::Title,
            Some(track_code.to_string()),
            "Title",
            ButtonStyle::Secondary,
        ),
        button(
            event_id,
            Action::StepIn,
            None,
            "Step in",
            ButtonStyle::Secondary,
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The card after the file is in. It keeps the title and the explanation.
pub fn track_card_closed_buttons(event_id: &str, track_code: &str) -> Vec<Button> {
    [
        button(
            event_id,
            Action::Title,
            Some(track_code.to_string()),
            "Title",
            ButtonStyle::Primary,
        ),
        button(
            event_id,
            Action::StepIn,
            None,
            "Step in",
            ButtonStyle::Secondary,
        ),
        button(
            event_id,
            Action::Leave,
            None,
            "Leave",
            ButtonStyle::Secondary,
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// One "Name the track" button per waiting track.
pub fn title_buttons(event_id: &str, track_codes: &[String]) -> Vec<Button> {
    track_codes
        .iter()
        .filter_map(|code| {
            let label = if track_codes.len() == 1 {
                "Name the track".to_string()
            } else {
                format!("Name track {code}")
            };
            button(
                event_id,
                Action::Title,
                Some(code.clone()),
                &label,
                ButtonStyle::Primary,
            )
        })
        .collect()
}

/// The field of the title modal.
pub const TITLE_FIELD: &str = "title";

/// The one-field modal that names a track.
pub fn title_modal(custom_id: &str, track_code: &str) -> ModalRequest {
    ModalRequest {
        custom_id: custom_id.to_string(),
        title: format!("Name track {track_code}"),
        field_id: TITLE_FIELD.to_string(),
        label: "Track title".to_string(),
        max_length: 80,
        numeric: false,
    }
}

fn member(
    db: &Db,
    event_id: &str,
    user_id: &str,
) -> Result<swap_db::ParticipantRecord, EngineError> {
    let participant = ParticipantRepo::get(db.conn(), event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    if matches!(
        participant.membership,
        Membership::Left | Membership::Removed
    ) {
        return Err(EngineError::ParticipantLeft);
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

/// Set the timezone for quiet hours. The zone comes from the button list.
pub fn set_participant_timezone(
    db: &Db,
    event_id: &str,
    user_id: &str,
    timezone: &str,
    now: i64,
) -> Result<(), EngineError> {
    let mut participant = member(db, event_id, user_id)?;
    if participant.timezone != timezone {
        participant.timezone = timezone.to_string();
        participant.updated_at = now;
        ParticipantRepo::upsert(db.conn(), &participant)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_region_has_at_most_25_zones_and_every_zone_parses() {
        for (region, _) in REGIONS {
            let buttons = zone_buttons("evt-1", "u1", region).unwrap();
            assert!(!buttons.is_empty() && buttons.len() <= 25, "{region}");
        }
        for (_, zone, _) in ZONES {
            assert!(zone.parse::<chrono_tz::Tz>().is_ok(), "{zone}");
        }
        assert_eq!(zone_for_token("skip"), Some(ZoneChoice::Skip));
        assert_eq!(zone_for_token("999"), None);
        assert_eq!(split_owner("user-09_eu"), Some(("user-09", "eu")));
        assert_eq!(split_owner("123_"), Some(("123", "")));
        assert_eq!(split_owner("_eu"), None);
    }

    #[test]
    fn an_extend_token_round_trips_and_fits_a_custom_id() {
        let buttons = extend_buttons("evt-1", "a0123456789abcdef", 1_764_412_800);
        assert_eq!(buttons.len(), 3);
        let custom_id = CustomId::parse(&buttons[2].custom_id).unwrap();
        assert_eq!(
            parse_extend_token(custom_id.token().unwrap()),
            Some((12, "a0123456789abcdef", 1_764_412_800))
        );
    }
}
