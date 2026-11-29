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
    Given an active classic event in the third exchange round
    When the host opens mission control
    Then R01 is the seed round
    And R02 and R03 are exchange rounds
    And each round shows submitted, working, offered, and gap counts as text
    And the app collapses the planned rounds into one row

  Scenario: The decision queue is empty
    Given an active round with no host decision
    When the host opens mission control
    Then the app shows the calm next call line with the round close time
    And the app shows at most one primary action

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

  Scenario: Mission control names the next round as the host task
    Given an active classic event with every turn of the current round resolved
    And a later round is planned
    When the host opens mission control
    Then mission control says that the next round is ready
    And the primary action opens the next round

  Scenario: Mission control leads to the reveal after the last round
    Given an active classic event with every planned round complete
    And the reveal channel is mapped
    When the host opens mission control
    Then the primary action is the reveal

  Scenario: Mission control leads to the channel settings before the reveal
    Given an active classic event with every planned round complete
    And no reveal channel is mapped
    When the host opens mission control
    Then the primary action opens the channel settings

  Scenario: The app waits on the first start until the event data is ready
    Given the event data is not ready for the first seconds
    When the app starts
    Then the app shows "Loading"
    And the app does not show an error
    And the app tries again for at most 8 seconds
    When the event data becomes ready
    Then the app shows the event

  Scenario: The app tells the host what to do when it cannot start
    Given the event data does not become ready during the full wait
    When the app stops the wait
    Then the app shows "Couldn't start"
    And the app tells the host the next step
    And the app shows the error code with a copy action
    And the app shows a "Report the problem" button
    And the app shows a Retry button that starts the wait again
    And the app does not show the words "local service"

  Scenario: Report the problem sends only the error code and the app version
    Given any error
    When the host selects Report the problem
    Then the new issue contains only the error code, the app version, and a question
    And the new issue contains no path, name, token, or event data
    And the app tells the host that the issue is public

  Scenario: The host sees why Continue is not available without an event name
    Given an event setup with no event name
    When the host opens event setup
    Then the event name field is empty and shows no sample event name
    And Continue is not available
    And the app shows "Name the event to continue."
    When the host types an event name
    Then Continue is available

  Scenario Outline: A new install uses the time zone of the computer
    Given the computer gives the time zone "<computer>"
    And the app has no saved settings
    When the host opens the settings
    Then the app shows the time zone "<shown>"
    And the host can select a different time zone

    Examples:
      | computer         | shown            |
      | America/New_York | America/New_York |
      | Etc/UTC          | UTC              |
      | Not/A_Zone       | UTC              |
