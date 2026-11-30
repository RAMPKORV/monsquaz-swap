@v1 @scheduler
Feature: Classic anonymous scheduling
  The scheduler must protect two hard invariants.
  A participant must never receive their own track.
  A participant must never receive a track twice.

  Scenario: Every participant receives one unseen track per round
    Given a locked roster of 8 participants with one seed track each
    And a classic schedule with 7 swap rounds
    When the host generates the schedule
    And the host commits the schedule
    Then each round assigns one track to each active participant
    And each round assigns each track to at most one participant
    And no assignment gives a participant their own track
    And no participant receives the same track twice

  @pending
  Scenario: A default classic event runs N total rounds
    Given a locked roster of 6 participants
    When the host creates a default classic event
    Then Round 1 is the seed round
    And the schedule has 5 exchange rounds
    And the event has 6 total rounds
    And the planner reports that each track can reach every eligible participant

  @pending
  Scenario: The planner warns about overcrowding
    Given a locked roster of 20 participants
    When the host opens the schedule planner
    Then the planner shows that each track can receive up to 20 contributors
    And the planner shows the projected event duration
    And the host can cap the number of rounds

  @pending
  Scenario: An infeasible schedule is refused
    Given a round where every eligible participant has already seen the only available track
    When the host tries to start the round
    Then the planner refuses the round
    And the planner lists the conflicted tracks and participants
    And the bot sends no offer

  Scenario: The host previews and edits the schedule
    Given a generated classic schedule
    When the host changes one assignment
    Then the planner validates the change
    And the planner blocks a change that creates a repeat or an own-track assignment
    And the change is recorded in the audit log

  Scenario: A manual edit swaps the two people in the round
    Given a generated classic schedule with fewer rounds than the full exposure
    When the host changes one assignment
    Then the two people swap tracks in that round
    And each person keeps one assignment in the round
    And the plan version and commitment change

  Scenario: A complete schedule has no valid single-cell swap
    Given a generated classic schedule with full exposure
    When the host opens one assignment
    Then the planner reports that no valid swap exists
    And the host can replace the draft or shorten the plan

  Scenario: Locking the schedule publishes a commitment
    Given a validated classic schedule
    When the host locks the schedule
    Then the bot posts a commitment hash to the event channel
    And the commitment does not include any file hash
    And the schedule cannot change without a new plan version

  Scenario: The plan check refuses a lock with an invalid round
    Given the host generated the schedule
    And a round of the plan leaves a cell empty
    When the host chooses "Lock with empty cells"
    Then the app names the round and the empty cell
    And the event stays in schedule review
    And the app asks the host to confirm that the cell stays empty
    And the app locks the schedule only after the host confirms

  @pending
  Scenario: The plan check explains a round that cannot be complete
    Given a round has more tracks than people who can take them
    When the host locks the schedule
    Then the app refuses the lock
    And the app names the tracks and every person who can take them

  Scenario: A participant gets the seal file with swap verify
    Given a revealed event with a committed plan
    When a participant runs "/swap verify"
    Then the bot sends the verification file to the participant
    And the message tells the participant how to check the file

  Scenario: Swap verify sends no seal before the reveal
    Given an active event with a committed plan
    And no revealed event for the participant
    When a participant runs "/swap verify"
    Then the bot sends no verification file
    And the bot tells the participant that the seal comes with the reveal

  Scenario: A participant in two revealed events picks the event to verify
    Given a participant in two revealed events
    When the participant runs "/swap verify"
    Then the bot shows one button for each revealed event
    And the bot sends no verification file yet
    When the participant presses the button of one event
    Then the bot sends the verification file of that event

  @pending
  Scenario: A replan creates a new commitment
    Given a locked schedule
    When the host replans the remaining rounds with a reason
    Then the app shows a diff of the changed assignments
    And the app creates a new plan version
    And the bot posts a new commitment
    And the app records the replan in the audit log

  @pending
  Scenario: A replan has no cap
    Given an event with two completed replans
    When the host replans the remaining rounds with a reason
    Then the app creates a new plan version
    And the bot posts a new commitment

  Scenario: The host confirms the empty cells before the lock
    Given the host generated a flexible schedule with 2 empty cells
    When the host chooses Lock with empty cells
    Then the app lists every empty cell
    And the app states that the turns do not happen
    When the host confirms the empty cells
    Then the app locks the schedule
    And the audit log records the empty cells that the host confirmed
    And the planner shows the empty cell count

  Scenario: A committed schedule shows its empty cells
    Given a locked schedule with 2 empty cells
    When the host opens the schedule planner
    Then the planner shows the locked state with 2 empty cells

  @pending
  Scenario: Setup saves the current event
    Given an event in the draft state or the signup state
    And a change to the name, the mode, or the rounds
    When the host saves the setup
    Then the app writes the change to that event
    And the app creates no other event
    And the audit log has one entry for each changed field

  Scenario: A schedule change clears the plan
    Given an event before the roster lock with a generated plan
    When the host changes a setting that shapes the schedule
    Then the app clears the plan
    And the app tells the host to generate the schedule again

  Scenario: A locked event refuses a core setting
    Given an event after the roster lock
    When the host changes a setting that is not the round length or the quiet hours
    Then the app refuses the change with one sentence
    And the sentence names when the setting locked
    And the stored settings do not change
    And the audit log has no entry

  Scenario: The round length changes after the lock
    Given an active event
    When the host changes the round length
    Then each round that is not open uses the new length
    And a round that is open keeps its deadline
    And the audit log has one entry for the round length
    And the audit log has one entry for the shifted planned deadlines

  Scenario: A change cannot break stored data
    Given an event with seeded tracks, stored files, or a plan
    When the host lowers the rounds below the planned rounds
    Then the app refuses the change
    And the app keeps the stored settings

  Scenario: A revealed event no longer changes
    Given a revealed event
    When the host opens event setup
    Then every setting is read-only
    And the page states that the settings no longer change
