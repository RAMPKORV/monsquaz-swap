pub const SWAP_COMMAND: &str = "swap";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlashCommand {
    Join,
    Status,
    Claim,
    Skip,
    Pause,
    Resume,
    Extend,
    Leave,
    Help,
    StepIn,
    Verify,
    Title,
    /// The co-host asks for the decisions that wait (MSW-266).
    Needs,
}

pub fn parse_swap_subcommand(value: &str) -> Option<SlashCommand> {
    Some(match value {
        "join" => SlashCommand::Join,
        "status" => SlashCommand::Status,
        "claim" => SlashCommand::Claim,
        "skip" => SlashCommand::Skip,
        "pause" => SlashCommand::Pause,
        "resume" => SlashCommand::Resume,
        "extend" => SlashCommand::Extend,
        "leave" => SlashCommand::Leave,
        "help" => SlashCommand::Help,
        "stepin" => SlashCommand::StepIn,
        "verify" => SlashCommand::Verify,
        "title" => SlashCommand::Title,
        "needs" => SlashCommand::Needs,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn participant_commands_are_recognized() {
        assert_eq!(parse_swap_subcommand("join"), Some(SlashCommand::Join));
        assert_eq!(parse_swap_subcommand("status"), Some(SlashCommand::Status));
        assert_eq!(parse_swap_subcommand("help"), Some(SlashCommand::Help));
    }

    #[test]
    fn host_commands_are_refused() {
        // Hosts act in the host app. The bot has no host check.
        for host in ["host-lock", "host-reveal", "host-status"] {
            assert_eq!(parse_swap_subcommand(host), None, "/swap {host}");
        }
    }

    #[test]
    fn unknown_commands_are_refused() {
        assert_eq!(parse_swap_subcommand("dance"), None);
    }

    #[test]
    fn removed_commands_are_refused_and_step_in_is_recognized() {
        for removed in ["submit", "schedule", "fillin"] {
            assert_eq!(parse_swap_subcommand(removed), None, "/swap {removed}");
        }
        assert_eq!(parse_swap_subcommand("stepin"), Some(SlashCommand::StepIn));
    }
}
