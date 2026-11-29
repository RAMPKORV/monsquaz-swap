@v1 @host-ui
Feature: Host interface
  The host sees the state of the event and the next decision.
  The demo build shows the host data transfer objects from the engine.

  Scenario: The host sees one next call
    Given an active classic event with an open decision
    When the host opens mission control
    Then the app shows one expanded next call
    And the app shows one primary action
    And the app lists the other decisions as numbered rows
    And the app does not show a separate decisions waiting list

  Scenario: The host sees the round numbering
    Given an active classic event in round 3
    When the host opens mission control
    Then the round grid shows R01 as the seed round
    And the round grid shows R02 and R03 as exchange rounds
    And the next call names the current round as Round 3
    And each round shows submitted, working, offered, and gap counts as text
    And the app collapses the planned rounds into one row

  Scenario: The decision queue is empty
    Given an active round with no host decision
    When the host opens mission control
    Then the app shows the calm next call line with the round close time
    And the app shows at most one primary action

  Scenario: The host decides an expired offer
    Given an async event with an expired offer
    When the host opens the expiry decision
    Then the app shows four choices: Pause the participant, Pause 24 h, Offer again, and Dismiss
    And no choice is the primary action
    And the app does not show a Cancel action

  Scenario: The bot row agrees with the gateway
    Given this computer runs the bot
    And the gateway is online
    When the host opens Settings
    Then the Bot runs on row says that this computer runs the bot
    And the app shows only one Reconnect bot action

  Scenario: The bot status control shows only the bot state
    Given an active classic event with an open round
    When the host opens mission control
    Then the bot status control shows the bot state
    And the bot status control does not show the round

  Scenario: The join phase starts with the copy action
    Given a join phase with open seed intake and missing seeds
    When the host opens mission control
    Then Copy join instructions is the primary action
    And the roster lock action is secondary

  Scenario: The reveal opens stream-safe
    Given a reveal package that is not published
    When the host opens the reveal show
    Then stream-safe mode is on
    And the app hides participant names
    And the app hides the host tools

  Scenario: The demo fixtures come from the engine
    Given the fixed engine fixture seed and clock
    When the fixture generator runs
    Then it writes one host payload for each event phase
    And the same run writes the same bytes
    And the check command fails when a committed fixture is stale
