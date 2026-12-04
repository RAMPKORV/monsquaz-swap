@v1 @deadlines
Feature: Deadlines, reminders, and extensions
  A deadline is a prompt for the host.
  A deadline is not a silent auto-advance.

  Scenario: One classic round has one shared deadline
    Given the host opens an exchange round for 24 hours
    When the round opens
    Then every offer in the round expires at the same deadline
    And a claim at any time before the deadline uses the same edit deadline
    And the bot states the deadline as a Discord timestamp

  Scenario: The final exchange round uses the final duration
    Given the host opens the last exchange round
    Then the round deadline is the final round length after the open
    And every offer in that round uses that deadline
    And an event with no final round length uses the round length

  Scenario: The host opens at most one round at a time
    Given a classic event with one open round
    When the host opens another round
    Then the app refuses the open
    And the host must resolve the active assignment first

  Scenario: A round with an unresolved turn does not close
    Given a classic round with one turn that has no submission and no host pass
    When the host opens the next round
    Then the app refuses the open
    And the app names the round and the track of the blocking turn
    When the host passes the track unchanged
    Then the round has no unresolved turn

  Scenario: The host moves a whole round deadline
    Given an open round with offered, claimed, and overdue assignments
    And one assignment has a later individual extension
    When the host moves the round deadline forward
    Then every offered, claimed, and overdue assignment follows the new deadline
    And overdue returns to claimed
    And the individual extension is preserved
    And the app re-arms every reminder
    And every holder receives one message
    And the app writes one audit entry

  Scenario: A moved deadline does not reopen submitted work
    Given a submitted assignment in the open round
    When the host moves the round deadline
    Then the submitted assignment stays submitted
    And the submitted assignment keeps its due time

  Scenario: A soft deadline does not move a track
    Given a claimed track whose deadline has passed
    When the deadline passes
    Then the app marks the assignment overdue
    And the bot notifies the host
    And the bot does not move the track
    And the host decides the next action

  Scenario: The deadline prompt offers a way to finish the turn
    Given a participant holds a claimed track
    When the edit deadline passes
    Then the bot sends a prompt to the participant
    And the prompt offers to send the file or to ask for more time

  Scenario: An extension message says to send the edited file
    Given a participant with a claimed track
    When the participant gets more time for the track
    Then the bot sends the new deadline to the participant
    And the message tells the participant to send the edited file before the new deadline

  Scenario: Reminders follow the percentage ladder
    Given an assignment window of 24 hours
    When the window reaches 50 percent, 80 percent, and 95 percent
    Then the bot sends one reminder at each step
    And the bot sends a final prompt at the deadline
    And the bot sends each reminder as a separate message

  Scenario: An unclaimed round offer gets the deadline reminders
    Given a rounds event with an open round
    And a participant who did not claim the offer
    When the round reaches 50 percent, 80 percent, and 95 percent of its length
    Then the bot sends one reminder at each step
    And each reminder has the Claim button and the Skip button
    And each reminder tells the participant to press Claim to get the file

  Scenario: By default every extension request asks the host
    Given an event with the default extension policy
    And a participant with a claimed track
    When the participant requests a 6-hour extension
    Then the app sends the request to the host
    And the deadline does not move until the host approves

  Scenario: The first extension auto-approves up to 6 hours
    Given an event where the host chose to approve the first 6 hours at once
    And a participant with 2 hours left on an assignment
    When the participant requests a 6-hour extension
    Then the app approves the extension
    And the deadline moves by 6 hours
    And the app records the extension

  Scenario: A second extension needs the host
    Given a participant who already used one extension
    When the participant requests another extension
    Then the app sends the request to the host
    And the deadline does not move until the host approves

  Scenario: A third extension is refused
    Given a participant who already used two extensions on one assignment
    When the participant requests another extension
    Then the app refuses the request
    And the deadline does not change
    And the bot says that no extension is left and names the deadline

  Scenario: A missed offer tells the person that nothing is needed
    Given a queue event
    When an offer to a participant expires
    Then the bot sends the participant one DM
    And the DM says that the participant must do nothing
    And the DM says that the next offer arrives in the same chat

  Scenario: A paused participant reads the state and the way back
    Given a participant who paused their offers
    When the participant uses the status command
    Then the answer says that the offers are paused
    And the answer names the status command
    And the answer does not name a penalty

  Scenario: By default a missed turn waits for the host
    Given an event with no auto-skip grace
    And a participant with a claimed track
    When the edit deadline passed many days ago
    Then the turn stays overdue
    And the host decides the turn

  Scenario: The host can choose to skip a missed turn after a grace period
    Given an event with an auto-skip grace of 2 hours
    And a participant with a claimed track
    When the edit deadline passes
    Then the turn stays overdue for 2 hours
    When the grace period ends
    Then the app skips the turn
    And the app marks the pair as seen
    And the track goes back for the next holder
    And the bot tells the host one time
    And the bot sends the participant one DM

  Scenario: The help names the status and the resume commands
    Given a participant who uses the help command
    Then the help names the status command
    And the help names the resume command

  Scenario: A classic claimed deadline miss counts as seen
    Given a participant in a classic event who claimed a track and did not submit
    When the deadline passes and the host marks the turn missed
    Then the app records the pair as seen
    And the track passes unchanged into the next round or a fill-in covers the turn
    And the bot tells the participant that the track goes on to the next person
    And the app reports the missed edit in the gap report

  Scenario: The deadline decision card offers clear actions
    Given a deadline decision card for a participant
    When the host opens the deadline decision card
    Then the host can extend the assignment by 6 hours
    And the host can mark the turn missed
    And the host can keep waiting
    And every action records an audit entry
    And marking the turn missed records the pair as seen
    And marking the turn missed asks the host to confirm
    And the confirmation names the participant and the consequence

  Scenario: The extension decision card offers clear actions
    Given an extension request decision card for a participant
    Then the host can approve the request
    And the host can refuse the request
    And an approval moves the deadline
    And every action records an audit entry

  Scenario: A file sent before the deadline counts as on time
    Given a participant with a claimed track in a classic event
    And the participant sends a file before the deadline
    When the bot reads the file after the deadline
    Then the app stores the file
    And the app opens no deadline decision for the track

  Scenario: A late file before the deadline check counts
    Given a claimed track whose deadline passed
    And the app has not opened a deadline decision for the track yet
    When the participant sends a file
    Then the app stores the file

  Scenario: A replacement file after the deadline is refused one time
    Given a participant who sent a file for a track before the deadline
    And the participant sends a different file after the deadline
    When the bot reads the same message more than one time
    Then the app does not store the different file
    And the bot tells the participant one time

  Scenario: A late file counts while the host decides
    Given an overdue track with an open host decision
    And the participant sends a file after the deadline
    When the bot reads the file
    Then the app stores the file

  Scenario: The host can move the open deadlines after an outage
    Given an offer and a claimed track whose deadlines passed during a bot outage
    When the app starts
    Then the app records no expiry and no overdue mark
    And the host gets one alert with the outage length and the affected tracks
    And the alert names the outage window for the join command
    And the alert offers one action that posts the re-join note in the announcement channel
    When the host accepts the recommended extension
    Then each deadline moves forward by the length of the outage
    And each affected participant gets one message with the new deadline

  Scenario: A file sent on time during an outage opens no deadline decision
    Given a participant who sent a file before the deadline during a bot outage
    When the deadline passes before the bot is online again
    Then the app does not mark the assignment overdue
    And the app opens no deadline decision for the track
    And the app stores the file when the bot is online again

  Scenario: The deadline reminder carries one Extend button
    Given a participant with a claimed track
    When the bot sends a deadline reminder
    Then the DM carries one Extend button and one "Leave event" button
    And the DM has no hour button

  Scenario: The Extend button asks before it requests an extension
    Given a participant with a claimed track and a deadline reminder
    When the participant presses Extend
    Then the bot asks the participant to confirm the request
    And the app does not request an extension yet

  Scenario: A confirmed extension records six hours
    Given an extension request that waits for the participant to confirm
    When the participant presses Confirm
    Then the app records one extension of 6 hours
    And the bot shows the new deadline

  Scenario: A double press of an extension button is one request
    Given a participant with a claimed track
    When the participant presses "6 more hours" two times
    Then the app records one extension

  Scenario: Another member cannot use a participant's buttons
    Given a participant whose DMs go to a private thread
    When another member presses "6 more hours" in that thread
    Then the app does not change the participant's deadline
    And another member cannot change the claim cap of that participant

  Scenario: An old extension button without hours shows the hour buttons
    Given a reminder with an extension button that names no hours
    When the participant presses the button
    Then the app does not request an extension
    And the bot answers with the hour buttons

  Scenario: The host extends a deadline that passed days ago
    Given a turn whose deadline passed six days ago
    When the host extends the deadline by six hours
    Then the new deadline of the turn is six hours from now
    And the round deadline does not change
    And the overdue card closes

  Scenario: The host adds a late file and the round continues
    Given a claimed track whose deadline has passed
    And the overdue decision is open
    When the host adds a file for the participant
    Then the turn counts as submitted at the real time
    And the app marks the turn late and added by the host
    And the original deadline does not change
    And the overdue decision closes
    And the round can continue

  Scenario: The host cannot add a file without a turn
    Given a participant with no claimed, overdue, or submitted turn
    When the host adds a file for the participant
    Then the app refuses with a plain reason
    And nothing changes

  Scenario: The host add message states the deadline as a Discord timestamp
    Given a participant with a deadline that has not passed
    When the host adds a file for the participant
    Then the direct message states the deadline as a Discord timestamp
    And the direct message offers to accept a newer file until the deadline

  Scenario: A host add after the deadline promises no newer file
    Given a participant whose deadline has passed
    When the host adds a file for the participant
    Then the direct message says that the file counts
    And the direct message does not offer a newer file

  Scenario: A clock jump delivers each missed reminder once
    Given a claimed track at 40 percent of its edit window
    When the clock jumps to 96 percent
    Then the bot sends the 50 percent reminder
    And the bot sends the 80 percent reminder
    And the bot sends the 95 percent reminder
    And the bot sends each reminder one time

  Scenario: A progress reminder names the action
    Given a claimed track at 95 percent of its edit window
    When the reminder time arrives
    Then the bot sends the 50, 80, and 95 percent reminders
    And the 95 percent reminder states to send the file here before the deadline
    And the 95 percent reminder shows one deadline

  Scenario: The claim reminder names both answers
    Given an open offer with a claim reminder
    When the reminder time arrives
    Then the bot sends one reminder
    And the reminder states to press Claim or Skip
    And the reminder shows one deadline

  # D-098: one default length, and a menu of the others.

  Scenario: The deadline card extends by the default with one press
    Given a deadline decision card for a turn that passed its deadline
    When the host presses "Extend 6 hours"
    Then the deadline moves by six hours
    And the app asks no question

  Scenario: The deadline card offers other lengths in a menu
    Given a deadline decision card for a turn that passed its deadline
    When the host opens the menu of the Extend button
    Then the menu lists 1, 3, 6, 12, and 24 hours
    And the menu states the consequence one time
    And the menu has a field for another length

  Scenario: A length from the menu moves the deadline by that length
    Given a deadline decision card for a turn that passed its deadline
    When the host chooses 3 hours in the menu of the Extend button
    Then the deadline moves by three hours
    And the participant gets a message with the new deadline

  Scenario: The deadline card takes another whole length
    Given the menu of the Extend button is open
    When the host types 48 in the field for another length and presses Extend 48 hours
    Then the deadline moves by 48 hours

  Scenario: The host cannot extend by less than 1 hour or by more than 7 days
    Given a deadline decision card for a turn that passed its deadline
    When the host asks for an extension of 0 hours or of 169 hours
    Then the app refuses the extension
    And the deadline does not change

  Scenario: The Extend button keeps the last length for the session
    Given the host chose 1 hour on a deadline decision card
    When the host opens the next deadline decision card
    Then the Extend button of that card says 1 hour
    And a new app session starts on 6 hours again

  Scenario: The host claims an offer for a participant
    Given a participant has an open offer
    When the host claims the offer for the participant
    Then the participant holds the track
    And the bot sends one receipt that names the host
    And the audit log names the host

  Scenario: The host skips a turn for a participant
    Given a participant holds a claimed track
    When the host skips the turn for the participant
    Then the participant never gets that track again
    And the bot sends one receipt that names the host
    And the audit log names the host

  Scenario: With auto-skip on, the overdue message says when the bot skips
    Given an event with auto-skip after 2 hours
    And a participant with a claimed track
    When the edit deadline passes
    Then the bot tells the participant the time when it skips the turn

  # R3 M2: both participant approval paths reset the reminders.
  Scenario: An approved extension warns again at the new deadline
    Given an event with auto-skip after 2 hours
    And a participant whose edit deadline passed
    When the participant asks for an extension and the host approves it
    And the new edit deadline passes
    Then the bot sends a new deadline message
    And the message gives the time when the bot skips the turn

  # R3 S6: a pending request does not stop auto-skip.
  Scenario: A pending extension states that auto-skip can still skip the turn
    Given an event with auto-skip after 2 hours
    And an extension policy that always asks the host
    When a participant asks for an extension
    Then the bot states that the deadline stays until the host answers
    And the bot gives the time when it skips the turn if the host does not answer

  # R5 participant S7: a host clock a few minutes behind Discord is not late.
  Scenario: A file sent within the clock skew is not late
    Given a claimed turn whose deadline is within the clock skew
    When the participant sends the file after the deadline but inside the skew
    Then the receipt does not mark the file late
    And the host sees no late mark on the turn

  # R5 host M4: a claim starts a fresh edit reminder ladder.
  Scenario: A claim after an offer reminder starts its own edit ladder
    Given an unclaimed offer that got its 50 percent reminder
    When the participant claims the offer after that reminder
    Then the claimed turn sends its own 50 percent edit reminder
    And a reminder from the offer does not hide an edit reminder

  # R5 participant S5: the persistent card follows the skip.
  Scenario: An auto-skip closes the participant's card
    Given a claimed turn that the bot skips after the grace
    When the bot skips the turn
    Then the bot queues the closed card for that turn
    And the closed card has no buttons

  # R3 host #3: auto-skip acts only on deadlines after the change.
  Scenario: Auto-skip turned on mid-event spares a turn that is already overdue
    Given a participant whose edit deadline passed
    When the host turns on auto-skip
    And the grace period passes
    Then the turn stays overdue
    And the host decides the turn

  # D-126/R9-1: an approval during a pause names no time, because the resume
  # moves the stored deadline again.
  Scenario: An extension approved during a pause names no deadline
    Given a paused event with a claimed turn
    When the host approves an extension
    Then the approval message names no time
    And the approval message says the deadline moves with the resume
    And the resume stores the shifted deadline once
