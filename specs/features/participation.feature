@v1 @participation @visibility
Feature: Participation, availability, and schedule visibility
  The host chooses how much work each person receives.
  The host chooses what participants see.
  The seed is not an edit.

  Scenario: Strict participation requires a high enough claim cap
    Given a classic event with 6 exchange rounds
    And a participant with a claim cap of 4
    When the host generates a strict schedule
    Then the planner refuses the plan
    And the planner names the participant and the required claim cap
    And the host can raise the claim cap, bench the person, or choose flexible participation

  Scenario: Flexible participation honors each claim cap
    Given a classic event with 6 exchange rounds
    And a participant with a claim cap of 3
    When the host generates a flexible schedule
    Then the participant receives the first 3 exchange rounds
    And the last 3 rounds show empty cells
    And the planner reports 3 coverage gaps
    And the host can fill the gaps with a fill-in or a manual edit

  Scenario: An away range creates a planned gap
    Given a participant with an away range from 3 December 2026 18:00 to 5 December 2026 18:00
    And flexible participation
    When the host generates the schedule
    Then the planner skips the participant in the rounds that overlap the away range
    And the planner reports the gap
    And strict participation refuses the plan and asks for flexible participation

  # D-117, R3 M4: the person learns which turns the away dates take.
  Scenario: The away dates name the rounds that the person gives up
    Given a participant with an away range in a flexible rounds event
    When the host records the away range
    Then the bot states that the participant gets no turn in a round that overlaps the range
    When the host starts the schedule
    Then the bot names each round in which the participant has no turn

  # D-124: an away range after a plan keeps the edit and states the truth.
  Scenario: Away dates after a plan name the turns that still stand
    Given a participant with a plan that gives them a turn
    When the host records an away range after the plan exists
    Then the app keeps the plan
    And the bot names the planned rounds that still hold the participant's turn
    And the bot says that the host can move the turn

  # D-125: away dates that overlap no planned turn change nothing.
  Scenario: Away dates after a plan with no turn say nothing changes
    Given a participant with a plan that gives them no turn in the away dates
    When the host records the away range
    Then the app keeps the plan
    And the bot says that nothing changes
    And the bot does not offer to move a turn

  # R3 M4: the queue has no rounds and reads no away dates.
  Scenario: Queue mode has no away dates
    Given a queue event
    When the host records an away range
    Then the app refuses the range
    And the app tells the host to pause the person instead

  Scenario: The host records an away range
    Given a participant on the roster
    When the host adds an away range with a start time, an end time, and a note
    Then the app stores the range in UTC
    And the app writes one audit entry
    And the participant row shows the away range

  Scenario: Participation keeps the own-assignments schedule by default
    Given an event with the default schedule visibility
    When a participant opens the schedule
    Then the participant sees only their own assignments
    And the participant does not see the full matrix
    And the participant does not see group names or the seed band

  Scenario: Open schedule discloses the visible assignments
    Given a host who chooses an open schedule
    Then the setup review shows a warning
    And the join instructions say that everyone can see who edits which track code in each round
    And the join instructions say that owners and titles stay hidden until the reveal

  Scenario: A claim cap below the plan is not silent
    Given a participant with a claim cap
    When the planner removes cells to honor the cap
    Then the plan is a draft with warnings
    And the host must confirm the gaps before the schedule locks

  Scenario: The status command shows the turns and the due times
    Given a participant with an open offer
    When the participant uses the status command
    Then the bot shows the number of edited tracks
    And the bot shows the open offer with the time by which the participant must claim it
    When the participant claims the offer
    And the participant uses the status command
    Then the bot shows the track as working with its due time
    And the bot does not show the open offer

  Scenario: The status command offers to change the choices
    Given a participant in a flexible classic event that is open for signups
    When the participant uses the status command
    Then the DM has one "Change limit" button
    And the "Change limit" button opens the claim cap picker

  Scenario: The status command offers no change after the signups close
    Given a participant in an event after the signups close
    When the participant uses the status command
    Then the DM has no button
    And a queue event that fixes the claim cap shows no button

  Scenario: An old limit button does nothing after the signups close
    Given a participant with a limit button from before the signups closed
    When the participant presses that button after the signups close
    Then the app does not change the claim cap
    And the bot states that the signups are closed

  Scenario: A claim sends the persistent track card
    Given a participant with an open offer
    When the participant claims the offer
    Then the bot sends one track card
    And the card carries Extend, Pause, Leave, Title, and Step in
    And the card stays in the chat

  Scenario: A submitted card keeps the pause control
    Given a participant who submitted their turn
    When the bot sends the card of the submitted turn
    Then the card carries Pause new offers
    And the help sentence that lists the card controls is true

  Scenario: The second status command sends a new status message
    Given a participant who used the status command
    When the participant uses the status command again
    Then the bot sends a new status message at the end of the chat
    And the bot changes the first status message to point to the new one

  Scenario: The pause confirmation states that an open offer survives
    Given a participant with an open offer
    When the participant pauses
    Then the bot confirms the pause
    And the confirmation states that the open offer is still theirs
    And the confirmation names the claim time

  Scenario: The pause button asks first and names the turns it gives up
    Given a participant with planned turns in later rounds
    When the participant presses Pause new offers on the track card
    Then the bot asks for a confirmation that names the turns that the participant gives up
    And the readiness of the participant does not change
    When the participant presses Pause
    Then the participant is paused
