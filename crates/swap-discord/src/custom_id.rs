use std::fmt;

use thiserror::Error;

/// Participant-facing actions carried by persistent Discord buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Join,
    Claim,
    Submit,
    Skip,
    /// Ask before a skip from the track card (D-107). The token is the turn.
    SkipAsk,
    /// Confirm the skip that the card asked about.
    SkipConfirm,
    /// Keep the turn, after the card asked about a skip.
    SkipCancel,
    /// Explain the offer in private. The offer DM carries no rule.
    OfferHelp,
    Pause,
    Resume,
    Extend,
    /// Ask the host for more time, after the reminder's Extend button.
    ExtendAsk,
    ExtendConfirm,
    ExtendCancel,
    Leave,
    Title,
    /// Explain stepping in for a track that needs a new editor.
    StepIn,
    FillIn,
    AcceptFillIn,
    DeclineFillIn,
    ConfirmLeave,
    ConfirmRestore,
    DeclineRestore,
    /// A person who left asks the host to restore them (D-107).
    AskRestore,
    Status,
    Schedule,
    Help,
    /// Set the claim cap. The token is the cap; none shows the choice.
    Tracks,
    /// Show the zones of one region. The token is the region; none shows
    /// the regions.
    Region,
    /// Set the timezone. The token is the zone index, or `skip`.
    Zone,
    /// Accept one co-host invite (MSW-117).
    CoHostAccept,
    /// Decline one co-host invite (MSW-117).
    CoHostDecline,
    /// Run one option of a co-host decision card (MSW-266). The token is
    /// `<card id>-<option>`.
    CoHostDecide,
    /// Run one option of a host decision card in the host alert thread
    /// (MSW-281). The token is `<assignment id>-<option>`.
    HostDecide,
    /// Add, change, or clear the note of one submitted turn (D-117). The
    /// token is the turn.
    Note,
    /// Confirm a pause after the bot named the turns it gives up (D-117).
    PauseConfirm,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Join => "join",
            Self::Claim => "claim",
            Self::Submit => "submit",
            Self::Skip => "skip",
            Self::SkipAsk => "skip_ask",
            Self::SkipConfirm => "skip_ok",
            Self::SkipCancel => "skip_no",
            Self::OfferHelp => "offer_help",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Extend => "extend",
            Self::ExtendAsk => "extend_ask",
            Self::ExtendConfirm => "extend_ok",
            Self::ExtendCancel => "extend_no",
            Self::Leave => "leave",
            Self::Title => "title",
            Self::StepIn => "step_in",
            Self::FillIn => "fillin",
            Self::AcceptFillIn => "accept_fill",
            Self::DeclineFillIn => "decline_fill",
            Self::ConfirmLeave => "leave_ok",
            Self::ConfirmRestore => "restore_ok",
            Self::DeclineRestore => "restore_no",
            Self::AskRestore => "restore_me",
            Self::Status => "status",
            Self::Schedule => "schedule",
            Self::Help => "help",
            Self::Tracks => "tracks",
            Self::Region => "region",
            Self::Zone => "zone",
            Self::CoHostAccept => "cohost_ok",
            Self::CoHostDecline => "cohost_no",
            Self::CoHostDecide => "cohost_go",
            Self::HostDecide => "host_go",
            Self::Note => "note",
            Self::PauseConfirm => "pause_ok",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "join" => Self::Join,
            "claim" => Self::Claim,
            "submit" => Self::Submit,
            "skip" => Self::Skip,
            "skip_ask" => Self::SkipAsk,
            "skip_ok" => Self::SkipConfirm,
            "skip_no" => Self::SkipCancel,
            "offer_help" => Self::OfferHelp,
            "pause" => Self::Pause,
            "resume" => Self::Resume,
            "extend" => Self::Extend,
            "extend_ask" => Self::ExtendAsk,
            "extend_ok" => Self::ExtendConfirm,
            "extend_no" => Self::ExtendCancel,
            "leave" => Self::Leave,
            "title" => Self::Title,
            "step_in" => Self::StepIn,
            "fillin" => Self::FillIn,
            "accept_fill" => Self::AcceptFillIn,
            "decline_fill" => Self::DeclineFillIn,
            "leave_ok" => Self::ConfirmLeave,
            "restore_ok" => Self::ConfirmRestore,
            "restore_no" => Self::DeclineRestore,
            "restore_me" => Self::AskRestore,
            "status" => Self::Status,
            "schedule" => Self::Schedule,
            "help" => Self::Help,
            "tracks" => Self::Tracks,
            "region" => Self::Region,
            "zone" => Self::Zone,
            "cohost_ok" => Self::CoHostAccept,
            "cohost_no" => Self::CoHostDecline,
            "cohost_go" => Self::CoHostDecide,
            "host_go" => Self::HostDecide,
            "note" => Self::Note,
            "pause_ok" => Self::PauseConfirm,
            _ => return None,
        })
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CustomIdError {
    #[error("custom id must have the form swap:<event>:<action>:<token>")]
    Malformed,
    #[error("event id is empty or contains unsafe characters")]
    InvalidEventId,
    #[error("unknown action: {0}")]
    UnknownAction(String),
    #[error("token contains unsafe characters")]
    InvalidToken,
    #[error("custom id must be at most 100 characters")]
    TooLong,
}

/// Stable button custom id. Never trust a custom id without re-checking the
/// event state and the actor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomId {
    event_id: String,
    action: Action,
    token: Option<String>,
}

impl CustomId {
    pub fn new(
        event_id: impl Into<String>,
        action: Action,
        token: Option<String>,
    ) -> Result<Self, CustomIdError> {
        let event_id = event_id.into();
        if !is_safe_segment(&event_id, 64) {
            return Err(CustomIdError::InvalidEventId);
        }
        if token
            .as_deref()
            .is_some_and(|token| !is_safe_segment(token, 64))
        {
            return Err(CustomIdError::InvalidToken);
        }
        let token_length = token.as_deref().map(str::len).unwrap_or(0);
        if 7 + event_id.len() + action.as_str().len() + token_length > 100 {
            return Err(CustomIdError::TooLong);
        }
        Ok(Self {
            event_id,
            action,
            token,
        })
    }

    pub fn event_id(&self) -> &str {
        &self.event_id
    }

    pub fn action(&self) -> Action {
        self.action
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn parse(value: &str) -> Result<Self, CustomIdError> {
        if value.len() > 100 {
            return Err(CustomIdError::TooLong);
        }
        let parts: Vec<&str> = value.split(':').collect();
        if parts.len() != 4 || parts[0] != "swap" {
            return Err(CustomIdError::Malformed);
        }
        let event_id = parts[1];
        if !is_safe_segment(event_id, 64) {
            return Err(CustomIdError::InvalidEventId);
        }
        let action = Action::parse(parts[2])
            .ok_or_else(|| CustomIdError::UnknownAction(parts[2].to_string()))?;
        let token = if parts[3].is_empty() {
            None
        } else if is_safe_segment(parts[3], 64) {
            Some(parts[3].to_string())
        } else {
            return Err(CustomIdError::InvalidToken);
        };
        Ok(Self {
            event_id: event_id.to_string(),
            action,
            token,
        })
    }
}

impl fmt::Display for CustomId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "swap:{}:{}:{}",
            self.event_id,
            self.action.as_str(),
            self.token.as_deref().unwrap_or("")
        )
    }
}

fn is_safe_segment(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_custom_id_round_trips() {
        let id = CustomId::new("evt-1", Action::Claim, Some("assign-7".to_string())).unwrap();
        assert_eq!(id.to_string(), "swap:evt-1:claim:assign-7");
        assert_eq!(CustomId::parse(&id.to_string()).unwrap(), id);
    }

    #[test]
    fn an_empty_token_is_allowed() {
        let id = CustomId::new("evt-1", Action::Help, None).unwrap();
        assert_eq!(id.to_string(), "swap:evt-1:help:");
        assert_eq!(CustomId::parse(&id.to_string()).unwrap().token(), None);
    }

    #[test]
    fn the_reminder_actions_round_trip() {
        for action in [
            Action::ExtendAsk,
            Action::ExtendConfirm,
            Action::ExtendCancel,
            Action::OfferHelp,
            Action::StepIn,
            Action::PauseConfirm,
        ] {
            let id = CustomId::new(
                "evt-1",
                action,
                Some("a0123456789abcdef-1764412800".to_string()),
            )
            .unwrap();
            assert_eq!(CustomId::parse(&id.to_string()).unwrap(), id);
        }
    }

    #[test]
    fn malformed_ids_are_refused() {
        assert_eq!(CustomId::parse("claim"), Err(CustomIdError::Malformed));
        assert_eq!(
            CustomId::parse("swap:evt-1:claim"),
            Err(CustomIdError::Malformed)
        );
        assert_eq!(
            CustomId::parse("other:evt-1:claim:"),
            Err(CustomIdError::Malformed)
        );
    }

    #[test]
    fn an_unknown_action_is_refused() {
        assert_eq!(
            CustomId::parse("swap:evt-1:dance:"),
            Err(CustomIdError::UnknownAction("dance".to_string()))
        );
    }

    #[test]
    fn unsafe_segments_are_refused() {
        assert_eq!(
            CustomId::parse("swap:../evt:claim:"),
            Err(CustomIdError::InvalidEventId)
        );
        assert_eq!(
            CustomId::new("evt-1", Action::Claim, Some("a:b".to_string())),
            Err(CustomIdError::InvalidToken)
        );
    }

    #[test]
    fn a_65_byte_event_id_is_refused() {
        let event = "e".repeat(65);
        assert_eq!(
            CustomId::new(event, Action::Claim, None),
            Err(CustomIdError::InvalidEventId)
        );
        let accepted = "e".repeat(64);
        assert!(CustomId::new(accepted, Action::Claim, None).is_ok());
    }

    #[test]
    fn ids_over_the_discord_limit_are_refused() {
        let event = "e".repeat(64);
        let token = "t".repeat(64);
        assert_eq!(
            CustomId::new(event.clone(), Action::Claim, Some(token)),
            Err(CustomIdError::TooLong)
        );
        assert_eq!(
            CustomId::parse(&format!("swap:{event}:claim:{}", "t".repeat(64))),
            Err(CustomIdError::TooLong)
        );
    }

    proptest::proptest! {
        #[test]
        fn parsing_arbitrary_text_never_panics(value in proptest::prelude::any::<String>()) {
            let _ = CustomId::parse(&value);
        }

        #[test]
        fn every_action_round_trips(
            event in "[A-Za-z0-9_-]{1,32}",
            token in proptest::option::of("[A-Za-z0-9_-]{1,32}"),
            action_index in 0usize..35,
        ) {
            let actions = [
                Action::Join,
                Action::Claim,
                Action::Submit,
                Action::Skip,
                Action::SkipAsk,
                Action::SkipConfirm,
                Action::SkipCancel,
                Action::OfferHelp,
                Action::Pause,
                Action::Resume,
                Action::Extend,
                Action::ExtendAsk,
                Action::ExtendConfirm,
                Action::ExtendCancel,
                Action::Leave,
                Action::Title,
                Action::StepIn,
                Action::FillIn,
                Action::AcceptFillIn,
                Action::DeclineFillIn,
                Action::ConfirmLeave,
                Action::ConfirmRestore,
                Action::DeclineRestore,
                Action::AskRestore,
                Action::Status,
                Action::Schedule,
                Action::Help,
                Action::Tracks,
                Action::Region,
                Action::Zone,
                Action::CoHostAccept,
                Action::CoHostDecline,
                Action::CoHostDecide,
                Action::HostDecide,
                Action::Note,
            ];
            let id = CustomId::new(event, actions[action_index], token).unwrap();
            let parsed = CustomId::parse(&id.to_string()).unwrap();
            proptest::prop_assert_eq!(parsed, id);
        }
    }
}

// Kani bounded check (MSW-135). The codec has no unsafe code, so the proof
// target is panic and overflow safety inside the documented size bound. Run
// `scripts/kani.sh`. The full String round-trip stays with the proptest and
// fuzz tests: CBMC does not bound std String allocation well.
#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// The segment predicate is a total function. The input allows 9 bytes and
    /// the product bound is 8, so the harness can observe a rejected 9-byte
    /// segment. A safe segment is never empty, fits the bound, and contains
    /// only the documented characters.
    #[kani::proof]
    #[kani::unwind(16)]
    fn a_safe_segment_is_total_and_sound() {
        let len: usize = kani::any();
        kani::assume(len <= 9);
        let bytes: [u8; 9] = kani::any();
        let Ok(text) = std::str::from_utf8(&bytes[..len]) else {
            return;
        };
        if is_safe_segment(text, 8) {
            kani::assert(!text.is_empty(), "a safe segment is not empty");
            kani::assert(text.len() <= 8, "a safe segment fits the bound");
            kani::assert(
                text.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                "a safe segment uses only the documented characters",
            );
        }
    }
}
