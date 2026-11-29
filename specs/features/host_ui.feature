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

  Scenario: The host decides an expired offer on the Next step card
    Given an async event with an expired offer
    When the host opens mission control
    Then the Next step card shows four choices: Pause the participant, Pause 24 h, Offer again, and Dismiss
    And each choice shows its consequence
    And no choice is the primary action
    And the app does not open a dialog for the decision
    And the app does not show a Cancel action
    And the app shows Offer again only when the event lets the host decide re-offers

  Scenario: The host dismisses all expired offers at once
    Given an async event with two or more expired offers
    And no participant has two or more expiry strikes
    When the host selects Dismiss all expiries
    Then the app records one Dismiss for each expired offer
    And the Next step card shows no expired offer
    And each participant keeps their expiry strikes
    And each track stays in the queue

  Scenario: Dismiss all leaves out a repeat offender
    Given an async event with two or more expired offers
    And one participant has two or more expiry strikes
    When the host opens mission control
    Then Dismiss all expiries does not include the offer of that participant
    And the app shows that offer as a single row

  Scenario: A new expiry after a dismiss opens a new alert
    Given the host dismissed an expired offer
    When a new offer to the same participant expires
    Then the app opens a new expiry alert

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
