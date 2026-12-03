@v1 @fillins
Feature: Skips and fill-ins
  A fill-in covers a skipped or stranded turn.
  A fill-in must never receive a track twice.

  Scenario: The fill-in pool has two tiers in classic mode
    Given a classic event with dedicated fill-in volunteers
    And signed-up non-seeders who became fill-ins at roster lock
    When a track needs a fill-in
    Then the app lists the dedicated fill-ins first
    And the app lists a seeded participant only when no dedicated fill-in is eligible

  Scenario: A seeded participant can take one extra turn
    Given a classic event with groups
    And no dedicated fill-in is eligible for track S7F3A
    And a seeded participant submitted their own turn in the current round
    And the plan never gives that participant track S7F3A
    When S7F3A needs a fill-in
    Then the app lists that participant as an extra turn
    And the extra turn does not count toward the claim cap of that participant
    And the reveal marks the extra turn as a fill-in

  Scenario: A participant cannot take a second extra turn in the same round
    Given a seeded participant took one extra turn in the current round
    When another track needs a fill-in in the same round
    Then the app does not list that participant
    And the app refuses an appointment for that participant

  Scenario: A participant planned for the track is refused
    Given a seeded participant whom the plan gives track S7F3A in a later round
    And the participant submitted their own turn in the current round
    When the host tries to appoint that participant as the fill-in for S7F3A
    Then the app refuses the appointment
    And the app does not list that participant as a candidate

  Scenario: A participant who skipped is not eligible
    Given a seeded participant who skipped their own turn in the current round
    When a track needs a fill-in
    Then the app does not list that participant

  Scenario: A participant who receives every track is never a candidate
    Given a classic event where the plan gives each participant every other track
    When a track needs a fill-in
    Then the app lists no seeded participant

  Scenario: A person who steps in ranks higher for fill-ins
    Given a stranded track with three eligible people in the same tier
    When one person presses Step in on the track card
    Then that person is first in the fill-in ranking of the tier
    When the person presses Step in again
    Then the ranking is the same as before

  Scenario: The Step in label shows the opt-in state
    Given a participant with a track card
    When the participant presses Step in
    Then the card button says "Stepped in"
    And the bot says that a second press undoes the opt-in

  Scenario: The host appoints a fill-in by default
    Given the fill-in flow is host_appoints
    And the host appoints an eligible fill-in for track S7F3A
    When the fill-in skips the offer before the claim
    Then the app opens a host decision for S7F3A
    And the decision shows the next eligible people

  Scenario: The automatic chain offers the slot to one person at a time
    Given the fill-in flow is auto_chain
    And a stranded track and four eligible fill-ins
    When the slot needs a fill-in
    Then the bot offers the track to the fill-in with the fewest edits
    And each offer gets the fill-in claim window to claim
    And the bot offers the track to the next fill-in after a skip or an expiry
    And the first claim wins
    And the bot makes at most 3 offers before the host decides

  Scenario: The automatic chain moves from tier 1 to tier 2
    Given the fill-in flow is auto_chain
    And two dedicated fill-ins and one eligible extra turn
    When both dedicated fill-ins skip the offer
    Then the bot offers the track to the eligible extra turn
    When the extra turn skips the offer
    Then the app opens a host decision

  Scenario: A chain offer has a separate claim and edit window
    Given the fill-in flow is auto_chain
    And the fill-in claim window is 6 hours
    And the fill-in edit window is 24 hours
    When the bot offers the track to a fill-in
    Then the offer expires 6 hours after the offer
    When the fill-in claims the offer 2 hours after the offer
    Then the edit is due 26 hours after the offer

  Scenario: The host orders a fill-in list
    Given the fill-in flow is host_list
    When a slot needs a fill-in
    Then the app opens a host decision
    When the host orders a list of many people
    Then the app accepts the list without a size limit
    And the bot offers the track down the list, one person at a time
    And each offer gets the fill-in claim window
    And the bot passes over a person who is not eligible now
    And the bot opens a host decision after the last person on the list

  Scenario: A fill-in chain survives a restart
    Given a fill-in chain with one open offer
    When the host app restarts
    And the offer expires
    Then the bot offers the track to the next person in the chain

  Scenario: A fill-in chain never moves a round
    Given a fill-in chain with one open offer
    When the deadline tick runs after the round deadline
    Then the app does not open the next round

  Scenario: The host sets the fill-in due time
    Given an open round with a round deadline
    When the host appoints a fill-in without a due time
    Then the due time is the later of the round deadline and 24 hours from now
    When the host sets a due time in the past
    Then the app refuses the appointment
    When the host sets a due time 15 days away
    Then the app refuses the appointment
    When the host sets a due time after the round deadline
    And the fill-in claims the offer
    Then the due time stays as the host set it
    And the next round waits for the fill-in

  Scenario: A fill-in is refused for a cell that is not stranded
    Given a track that already has a submitted turn in the round
    When the host appoints a fill-in for that track
    Then the app refuses the appointment
    And the app does not offer the track

  Scenario: A fill-in has never seen the track
    Given a fill-in who has already worked on track S7F3A
    When S7F3A needs a fill-in
    Then the app does not offer S7F3A to that fill-in
    And the app offers it to another eligible fill-in

  Scenario: A dedicated fill-in edit counts toward the claim cap
    Given a dedicated fill-in with a claim cap of 4
    And the fill-in has completed 2 edits
    When the fill-in accepts a third edit
    Then the app records 3 completed handoffs
    And the app does not offer a fifth handoff

  Scenario: No eligible fill-in exists
    Given a skipped slot with no eligible fill-in
    When the fill-in offers end
    Then the classic mode passes the track unchanged to the next holder
    And the queue mode returns the track to the pool
    And the app does not repeat a track to rescue the slot

  Scenario: A fill-in rescue is credited
    Given a seeded participant who rescued a slot as a fill-in
    When the reveal runs
    Then the credits mark that turn as a fill-in rescue
    And the credits mark the participant's planned turns as plain credits
    And the participant is credited in the round where they worked

  Scenario: A final fill-in can name the track
    Given a fill-in who is the last editor of a track
    When the track reaches the final submission
    Then the bot asks the fill-in for the final title
    And the app stores the title for the reveal

  Scenario: A fill-in chain re-offers an expired pair only as a last resort
    Given a fill-in pair that expired
    When the automatic chain looks for the next person
    And another fill-in can take the track
    Then the chain does not offer the expired pair
    When no other person can take the track
    Then the chain offers the expired pair
    And a host appointment can offer the pair at once

  Scenario: The host passes a stranded track unchanged
    Given a track with a stranded holder in an open round
    When the host passes the track unchanged
    Then the app stops any active fill-in chain
    And the app closes the fill-in decision
    And the app counts the turn as resolved
    And the track keeps no holder
    And the audit log records the pass
    And the next round can open when every turn is resolved

  Scenario: The fill-in review explains each ineligible person
    Given a stranded track and a fill-in volunteer
    When the host opens the fill-in review
    Then the eligible people are in rank order
    And every ineligible person has a reason
    And the reasons include the held track and the missing own turn

  Scenario: A fill-in is available only from a stranded cell in an open round
    Given a running event with an active holder
    When the host asks for fill-in availability
    Then the app refuses the active holder
    When the holder skips after the claim
    Then the same round accepts a fill-in
    And a later closed round refuses one

  Scenario: The fill-in review explains a track that no one can take
    Given a stranded track
    And no person can take a fill-in turn
    When the host opens the fill-in review
    Then the review states that no one can take the track
    And the review offers an action that passes the track on unchanged
    And the review states what happens to the track after the action

  Scenario: The fill-in review offers no pass for a turn that cannot be passed
    Given a submitted turn
    When the host opens the fill-in review
    Then the review offers no pass control

  Scenario: A fill-in wins over a late original holder
    Given a participant who missed the deadline of a claimed turn
    And the host marked the turn missed
    And a fill-in claimed the track
    When the original holder submits a file
    Then the app refuses the file
    And the fill-in keeps the track

  # D-125: a pause freezes manual fill-in appointment.
  Scenario: A pause freezes a manual fill-in
    Given a stranded track in an active round
    And a paused event
    When the host opens the fill-in review
    Then the review offers no appointment
    And the app refuses the appointment with a state error

  Scenario: The empty fill-in review does not pass on Enter
    Given a stranded track
    And no person can take a fill-in turn
    When the host opens the fill-in review
    And the host presses Enter
    Then the app does not pass the track

    Given a stranded track
    And no person can take a fill-in turn
    When the host opens the fill-in review
    And the host presses Enter
    Then the app does not pass the track

  Scenario: A pass of a stranded track needs a confirm
    Given a stranded track
    When the host chooses "Pass unchanged"
    Then the app asks the host to confirm the pass
    And the confirmation names the track and the consequence
    And the app passes the track only after Confirm
