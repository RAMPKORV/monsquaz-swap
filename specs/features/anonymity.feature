@v1 @anonymity
Feature: Anonymity until reveal
  Participants must not learn who made what before the reveal.
  The host can see the mapping.

  Scenario: A participant view hides the owner
    Given a track with a known owner and contributors
    When a participant views the track
    Then the view shows the opaque track code and the assignment
    And the view does not show the owner
    And the view does not show earlier contributors
    And the view does not show the original title
    And the view does not show comments

  Scenario: The outbound file name hides the lineage
    Given a track version with a holder and a version number
    When the bot sends the file to the next participant
    Then the file name is the event name, the turn, and the recipient name, plus the extension
    And the file name has no track code
    And the file name has no holder name
    And the file name has no version number
    And the file name has no original file name

  # D-122: names with marks become ASCII in a file name.
  Scenario: A file name uses ASCII letters for the recipient name
    Given a recipient whose name is Åsa
    When the bot names the delivered file
    Then the file name contains Asa
    And a name with fewer than 2 ASCII letters becomes You

  Scenario: The starter pack arrives as the Round 1 file
    Given a rounds event with a starter pack
    When the bot sends the starter pack to a participant
    Then the file name has the event name, R1, and the name of the participant
    And the file name keeps the extension of the pack file of the host

  Scenario: Public progress does not expose a person
    Given an active round with one late participant
    When the bot posts public progress before the deadline
    Then the post shows the round state and the next deadline
    And the post shows only totals
    And the post does not name the late participant

  Scenario: The default schedule shows only the caller's assignments
    Given an event with the default schedule visibility
    When a participant opens the schedule
    Then the participant sees only their own past and future assignments
    And the participant does not see the full matrix
    And the participant does not see group membership or group names
    And the participant does not see the R1 seed band

  Scenario: An open schedule shows assignments only
    Given a host who enabled the open schedule
    When a participant opens the schedule before the reveal
    Then the participant sees which participant edits which track code in each round from R2 to RN
    And the participant does not see the seed owners
    And the participant does not see titles or comments
    And the join card disclosed the open schedule

  Scenario: The host planner shows the R1 seed band
    Given a locked roster with seed owners
    When the host opens the schedule planner
    Then the planner shows one R1 seed row per track and owner
    And the exchange matrix starts at R2
    And the seed band is host-only

  Scenario: Comments are host and reveal only
    Given a submission with a comment
    When the next participant receives the track
    Then the next participant does not receive the comment
    And the host can read the comment
    And the comment can be published at the reveal

  Scenario: Skips stay private
    Given a participant who skipped a turn
    When another participant opens the event view
    Then the other participant does not see the skip
    And the host sees the skip
    When the reveal runs
    Then the skip appears as an anonymous gap by default

  Scenario: Stream-safe mode hides the mapping
    Given the host opens the reveal presenter
    When stream-safe mode is on
    Then the presenter hides the owner and contributor mapping
    And the presenter redacts Discord IDs
    And the host can switch back only behind a confirmation

  Scenario: A small event is not blocked
    Given a host who creates an event with 3 participants
    When the host starts the event
    Then the app starts the event
    And the plan has no empty cell

  Scenario: The reveal order does not follow submission time
    Given submissions at different times
    When the reveal orders the tracks
    Then the order is HMAC-sorted by track code and event secret
    And the order is not the submission order
