@v1 @groups
Feature: Classic group swaps
  Groups apply to classic mode only.
  Async mode uses one global queue.

  Scenario: The host chooses a schedule strategy
    Given a classic event with a seeded track for every participant
    When the event setting selects the balanced, random matching, or cyclic strategy
    Then the plan contains no repeat and no own track
    And the plan is the same for the same input and seed
    And the balanced strategy does not increase repeated handoffs

  @pending
  Scenario: The planner suggests groups
    Given a classic event with 20 expected participants
    When the host opens the event wizard
    Then the planner suggests 4 groups of 5 participants
    And the planner shows the projected fun score and guardrails
    And the host can accept or override the suggestion

  Scenario: Group sizes stay in the soft bounds
    Given a plan with a group of 3 participants
    When the host previews the plan
    Then the planner warns that the group is smaller than 5
    And the host can override the warning
    And the planner does not block the plan unless another hard invariant fails

  Scenario: Participants rotate between groups
    Given a classic event with 2 groups and a 4-round phase
    When the phase ends
    Then the planner rotates participants to the other group
    And the tracks stay in their original group
    And no participant receives a track they have seen

  Scenario: Track pools rotate between groups
    Given a classic event with 2 groups and a 4-round phase
    When the phase ends
    Then the planner moves the track pools one group forward
    And the participants stay in their group
    And no participant receives a track they have seen
    And no participant receives their own track

  Scenario: Merge and re-split changes group membership
    Given a classic event with 2 equal groups
    When the planner uses merge and re-split rotation
    Then the groups merge and split again at each phase
    And the plan keeps every person with their own track group
    And no participant receives a track they have seen

  Scenario: Rotate both is refused
    Given a classic event with groups
    When the host selects rotate both
    Then the app refuses the setting
    And the planner never generates a rotate-both plan

  Scenario: The swap cadence targets 3 to 5 phases
    Given a classic event with 8 rounds
    When the host uses the default groups
    Then the planner sets K to 2
    And the plan has 4 phases

  @pending
  Scenario: Exhausted swap warns when it cannot fire
    Given a classic event with 8 rounds and a group of 10 participants
    When the host selects "swap when exhausted"
    Then the planner warns that the group cannot exhaust before the event ends
    And the planner suggests a K-round swap

  @pending
  Scenario: An infeasible phase falls back to the global pool
    Given a group that cannot fill the next round
    When the planner validates the phase
    Then the planner uses the global pool for that phase
    And the planner preserves the seen ledger
    And the planner notifies the host
    And the next phase restores groups

  @pending
  Scenario: Unequal groups get a warning
    Given a plan with group sizes 12 and 5
    When the host previews the plan
    Then the planner warns about the size ratio
    And the planner suggests a rebalance
    And the host can override

  @pending
  Scenario: Hidden group membership
    Given a classic event with groups
    When a participant opens the season view
    Then the participant sees the current assignment
    And the participant does not see a group name or other groups

  Scenario: Merge is a repair, not a routine phase
    Given a draft classic plan with an underfilled group after participants leave
    When the host repairs the groups
    Then the planner merges or re-splits the groups
    And the planner writes a new plan version with the reason group repair
    And the app records the repair in the audit log
    And a routine plan generation does not merge groups

  @pending
  Scenario: The host sees the fun score
    Given a generated classic plan
    When the host opens the planner
    Then the host sees the projected fun score and guardrails

  @pending
  Scenario: The participant does not see the fun score
    Given a generated classic plan
    When a participant opens the season view
    Then the participant does not see the fun score
