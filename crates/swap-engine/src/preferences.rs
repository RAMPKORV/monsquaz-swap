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

/// The most tracks that the event states for one person, when it has a
/// number: the editing rounds, or the async claim cap and planned count. A
/// lower limit is never a promise; the join DM says "up to".
pub fn stated_maximum(settings: &EventSettings) -> Option<u32> {
    match settings.mode {
        // The host can set an async claim cap above MAX_TRACKS.
        Mode::Async => settings
            .async_claims_per_participant
            .or(settings.async_expected_songs)
            .map(|count| count.max(1)),
        Mode::Classic => settings.rounds.map(|rounds| rounds.clamp(1, MAX_TRACKS)),
    }
}

/// The most tracks one person can cap in the menu and the form. It never
/// passes MAX_TRACKS; without a stated number it is MAX_TRACKS.
pub fn claim_cap_max(settings: &EventSettings) -> u32 {
    stated_maximum(settings)
        .unwrap_or(MAX_TRACKS)
        .clamp(1, MAX_TRACKS)
}

/// The claim caps below the maximum, for the select menu: the smallest cap to
/// the maximum minus one. `None` when the event fixes the cap, because no
/// lower value is possible.
pub fn lower_cap_range(settings: &EventSettings) -> Option<(u32, u32)> {
    let minimum = minimum_tracks(settings);
    let maximum = claim_cap_max(settings);
    (minimum < maximum).then_some((minimum, maximum - 1))
}

/// "track" for one and "tracks" for more.
pub fn tracks_word(count: u32) -> &'static str {
    if count == 1 { "track" } else { "tracks" }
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

/// The join question: keep the maximum, or set a lower limit.
pub fn lower_limit_buttons(event_id: &str, user_id: &str, maximum: u32) -> Vec<Button> {
    [
        (
            "Keep the maximum",
            maximum.to_string(),
            ButtonStyle::Primary,
        ),
        ("Set a lower limit", String::new(), ButtonStyle::Secondary),
    ]
    .into_iter()
    .filter_map(|(label, value, style)| {
        button(
            event_id,
            Action::Tracks,
            Some(owned(user_id, &value)),
            label,
            style,
        )
    })
    .collect()
}

/// The select menu of the claim caps below the maximum. The menu carries the
/// same token as the "Set a lower limit" button, so one handler serves both.
pub fn cap_menu(event_id: &str, user_id: &str, range: (u32, u32)) -> Option<SelectMenu> {
    let (minimum, below_maximum) = range;
    let custom_id = CustomId::new(event_id, Action::Tracks, Some(owned(user_id, ""))).ok()?;
    Some(SelectMenu {
        custom_id: custom_id.to_string(),
        placeholder: "Pick the most tracks you want to edit".to_string(),
        options: (minimum..=below_maximum)
            .map(|count| SelectOption {
                label: format!("Up to {count} {}", tracks_word(count)),
                value: count.to_string(),
            })
            .collect(),
    })
}

/// The button that opens the one-field form for a number outside the menu.
pub fn other_cap_button(event_id: &str, user_id: &str) -> Option<Button> {
    button(
        event_id,
        Action::TracksOther,
        Some(owned(user_id, "")),
        "Other number…",
        ButtonStyle::Secondary,
    )
}

/// The field of the claim cap form.
pub const CAP_FIELD: &str = "cap";

/// The one-field form for a claim cap that the menu does not list.
pub fn cap_modal(custom_id: &str, minimum: u32, maximum: u32) -> ModalRequest {
    ModalRequest {
        custom_id: custom_id.to_string(),
        title: "Set a lower limit".to_string(),
        field_id: CAP_FIELD.to_string(),
        label: format!("A number from {minimum} to {maximum}"),
        max_length: 2,
    }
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
/// the signups close.
pub fn status_buttons(
    event_id: &str,
    user_id: &str,
    state: EventState,
    settings: &EventSettings,
) -> Vec<Button> {
    let open = matches!(state, EventState::Draft | EventState::Signup);
    let tracks = (open && picks_tracks(settings) && lower_cap_range(settings).is_some())
        .then(|| {
            button(
                event_id,
                Action::Tracks,
                Some(owned(user_id, "")),
                "Change tracks",
                ButtonStyle::Secondary,
            )
        })
        .flatten();
    tracks
        .into_iter()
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

/// Set the claim cap. It is allowed only before the signups close. The
/// same count again changes nothing.
pub fn set_participant_tracks(
    db: &Db,
    event_id: &str,
    user_id: &str,
    count: u32,
    now: i64,
) -> Result<u32, EngineError> {
    let event = EventRepo::get(db.conn(), event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if !matches!(event.state, EventState::Draft | EventState::Signup) {
        return Err(EngineError::WrongEventState {
            action: "claim cap",
            state: event.state,
            expected: "draft or signup",
        });
    }
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let maximum = claim_cap_max(&settings);
    if count > maximum {
        return Err(EngineError::ClaimCapTooHigh {
            requested: count,
            maximum,
            rounds: settings.rounds,
        });
    }
    let count = count.clamp(minimum_tracks(&settings), maximum);
    let mut participant = member(db, event_id, user_id)?;
    if participant.max_handoffs != count {
        participant.max_handoffs = count;
        participant.updated_at = now;
        ParticipantRepo::upsert(db.conn(), &participant)?;
        AuditRepo::insert(
            db.conn(),
            event_id,
            now,
            "Participant",
            "Claim cap set",
            None,
            &serde_json::json!({ "claimCap": count }).to_string(),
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
    fn the_cap_range_follows_the_mode() {
        // Strict: the cap is the editing rounds, so no lower limit exists.
        let strict = EventSettings {
            rounds: Some(4),
            ..EventSettings::default()
        };
        assert_eq!(stated_maximum(&strict), Some(4));
        assert_eq!(lower_cap_range(&strict), None);

        // Flexible: every cap from 1 to one below the rounds.
        let flexible = EventSettings {
            rounds: Some(8),
            handoff_policy: Some("Flexible".to_string()),
            ..EventSettings::default()
        };
        assert_eq!(stated_maximum(&flexible), Some(8));
        assert_eq!(lower_cap_range(&flexible), Some((1, 7)));

        // A classic event without rounds: 1 to one below MAX_TRACKS.
        let open = EventSettings::default();
        assert_eq!(lower_cap_range(&open), Some((1, MAX_TRACKS - 1)));

        // Async: the planned count is the stated maximum, and the host sets
        // the cap, so no participant menu exists.
        let async_event = EventSettings {
            mode: Mode::Async,
            async_expected_songs: Some(6),
            ..EventSettings::default()
        };
        assert_eq!(stated_maximum(&async_event), Some(6));
        assert!(!picks_tracks(&async_event));
        assert_eq!(claim_cap_max(&async_event), 6);
    }

    #[test]
    fn the_menu_lists_only_the_caps_below_the_maximum() {
        let menu = cap_menu("evt-1", "u1", (1, 3)).unwrap();
        let values: Vec<&str> = menu
            .options
            .iter()
            .map(|option| option.value.as_str())
            .collect();
        assert_eq!(values, ["1", "2", "3"]);
        assert_eq!(menu.options[0].label, "Up to 1 track");
        assert_eq!(menu.options[2].label, "Up to 3 tracks");
        let custom_id = CustomId::parse(&menu.custom_id).unwrap();
        assert_eq!(custom_id.action(), Action::Tracks);
        assert_eq!(split_owner(custom_id.token().unwrap()), Some(("u1", "")));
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
