@v1 @pause
Feature: The paused clock and the edges of a stop
  A pause freezes every time judgement at the pause start.
  A stop keeps the open turns until the host publishes.

  Scenario: A claim during a pause is on time
    Given a paused event with an open offer
    And the stored claim deadline has passed in real time
    When the person claims the offer
    Then the app accepts the claim
    And the edit deadline counts from the pause start

  Scenario: A seed during a paused signup is on time
    Given a paused signup
    When a new person sends a seed after the stored deadline
    Then the app stores the seed
    And the app does not hold a late seed for the host

  Scenario: A submission during a pause is on time
    Given a paused event and a person who holds a track
    When the person sends a file after the stored edit deadline
    Then the app stores the file
    And the app does not mark the turn late
    And the receipt names the fixed edit deadline and its condition
    And a newer file after the fixed deadline is refused

  # R10-1: a held edit reminder rebuilds its deadline and its Extend token.
  Scenario: A held edit reminder names the deadline after the resume
    Given a paused event with a claimed turn and a held edit reminder
    When the host resumes the event
    Then the reminder names the new deadline
    And the Extend button carries the new deadline

  # R11: a held edit reminder is cancelled when the turn is submitted.
  Scenario: A held edit reminder is cancelled when the turn is submitted
    Given a paused event with a claimed turn and a held edit reminder
    When the person sends the file during the pause
    And the event resumes
    Then the app does not send the old reminder

  # R11: a held no-more-extensions prompt names the new deadline.
  Scenario: A held no-more-extensions prompt names the new deadline
    Given a paused event with a claimed turn and a held no-more-extensions prompt
    When the event resumes
    Then the prompt names the new deadline
    And the prompt names the new skip time

  # R12: the prompt stays with its own turn.
  Scenario: A held no-more-extensions prompt stays with its own turn
    Given a paused event with a held no-more-extensions prompt for one turn
    And a newer claimed turn for the same person
    When the first turn is submitted during the pause
    And the event resumes
    Then the app cancels the old prompt
    And the app does not send it for the newer turn

  # R10-1: a nudge during a pause names no deadline.
  Scenario: A nudge during a pause names no deadline
    Given a paused event and a person who holds a track
    When the host sends a nudge
    Then the nudge names no time
    And the resume names the shifted deadline

  # R10-1: a refusal during a pause names no deadline.
  Scenario: A no-more-extensions answer during a pause names no deadline
    Given a paused event and a person who holds a track with no extension left
    When the person asks for more time
    Then the answer names no time
    And the answer says the deadline moves with the resume
    And the resume names the shifted deadline

  # R11: the participant's own extension answer during a pause names no time.
  Scenario: An extension answer during a pause names no deadline
    Given a paused event and a person who holds a track
    When the person confirms an extension
    Then the answer names no time
    And the answer says the deadline moves with the resume
    And the resume names the shifted deadline

  # D-126/R9-1: the bot intake finds the paused signup for a newcomer.
  Scenario: A newcomer seed during a paused signup is stored
    Given a paused signup
    When a person with no participant row sends a seed
    Then the app stores the seed
    And the person joins the event

  Scenario: A paused pack names a passed seed deadline as passed
    Given a paused signup whose stored seed deadline has passed
    When the host adds a seeded person
    Then the pack says that the deadline has passed
    And the pack names no time

  Scenario: The status names a paused event
    Given a paused event and a person who holds a track
    When the person asks for the status
    Then the answer says that the swap is paused
    And the answer says that the deadlines wait
    And the answer does not say that a deadline passed

  Scenario: The status names the queue stop while a turn is held
    Given a stopped queue and a person who holds a turn
    When the person asks for the status
    Then the answer says that the queue stopped
    And the answer still names the held turn

  Scenario: A paused signup answers a new join
    Given a paused signup
    When a new person runs the join command
    Then the bot asks for the seed
    And the answer says that the swap is paused

  Scenario: The host stops a paused queue
    Given a paused queue
    When the host stops the queue
    Then the app records the stop
    And the queue sends no more offers

  Scenario: A stopped queue with open turns still blocks the reveal
    Given a stopped queue with an open turn
    When the host publishes the reveal
    Then the app refuses the publish
    And the blocker names the open turn
    When the open turn ends
    Then the host can publish the reveal

  Scenario: The title window does not block the reveal
    Given a stopped queue with no open turn
    When the title window has passed
    Then the app reports that the window passed
    And the host can publish the reveal
    And the final editor can still rename the track

  Scenario: The claim window locks when the event starts
    Given a locked roster in schedule review
    When the host changes the claim window
    Then the app saves the change
    When the event starts
    Then the app refuses a later claim window change
    And the refusal names the start

  Scenario: Away dates are refused after the lock
    Given a locked event
    When the host adds an away range
    Then the app refuses the range
    And the app stores no away range

  Scenario: A left person who asks again reads the restore route
    Given a person who left the event
    When the person runs the join command
    Then the answer says that the person left
    And the answer tells the person to ask the host
    And the answer carries the restore button
    When the person asks for the status
    Then the same answer comes in private

  Scenario: A stale Extend button names the earlier deadline
    Given a person who holds a track
    And an Extend button from an earlier deadline
    When the person presses the button
    Then the answer says that the earlier deadline is stale
    And the answer says that the track is still the person's

  Scenario: The stop DM names the edit deadline for a claimed turn
    Given a stopped queue
    And a person who claimed a turn
    When the person reads the stop message
    Then the message names the edit deadline
    And the message does not name the claim deadline

  Scenario: A rate-limited join DM stays in the outbox
    Given a signup with no starter pack
    When a new person joins and Discord rate-limits the join DM
    Then the join DM stays in the outbox
    And the bot tries it again

  Scenario: The submission receipt marks the newer-file ask
    Given a person who submits a file before the deadline
    When the bot sends the receipt
    Then the receipt is a file ask
    And the thread copy carries the mention line

  Scenario: The title command renames a named track
    Given a final editor and a track with a title
    When the final editor runs the title command
    Then the bot offers the name and rename action
    When the final editor sends a new title
    Then the app saves the new title

  Scenario: A revoked queue turn does not change the turn numbers
    Given a person with a revoked turn
    And the same person with a later submitted turn
    When the bot names the later turn
    Then the later turn is turn 1
    And the revoked turn has no number

  Scenario: A closed card edits the stored card of the same turn
    Given a person with a stored track card
    When the turn ends after a claim
    Then the bot edits the stored card
    And the card has no live buttons

  Scenario: The delete needs the exact event name
    Given an event with a name
    When the host types another name
    Then the app refuses the delete
    When the host types the exact name
    Then the app deletes the event

  Scenario: The title window moves with the pause
    Given a paused queue that the host stops
    Then the title round opens at the pause clock
    And the ask names no absolute time
    When the host resumes the event
    Then the stored title window moves by the pause length

  Scenario: The queue claim window locks at the queue start
    Given a queue in schedule review
    When the host changes the claim window
    Then the app saves the change
    When the host starts the queue
    Then the app refuses a later claim window change
    And the refusal says that the queue started
