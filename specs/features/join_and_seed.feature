@v1 @join
Feature: Joining and seeding
  A participant joins by submitting a seed track.
  A signup without a seed does not make a participant.

  Scenario: A guild member joins by submitting a seed
    Given an open event in the join phase
    When a guild member submits an allowed seed file and accepts the rules
    Then the app records the member as seeded
    And the bot sends a receipt that names the file and how to replace the seed
    And the receipt does not show a track code
    And the seed is not visible to other participants

  Scenario: Blocked DMs use a private thread
    Given a guild member who cannot receive direct messages
    And the host turned on the private-thread fallback
    When the member uses the join command
    Then the bot sends the join message in a private thread for the member
    And the bot adds the member to that thread

  Scenario: Signup collects scheduling inputs
    Given a guild member who joins
    Then the app records the display name of the member
    And the app records the claim cap of the member

  Scenario: The join DM states the maximum and offers a lower limit
    Given a strict classic event with 4 editing rounds that is open for signups
    When a guild member uses the join command
    Then the bot sends a DM that says the member edits 4 tracks
    And the DM has a "Keep maximum" button and a "Set a lower limit" button
    And the "Keep maximum" button is the primary button
    And the DM has no claim cap number button

  Scenario: The join DM states the three rules
    Given an open event in the join phase
    When a guild member uses the join command
    Then the join DM states that names stay secret until the reveal
    And the join DM states that the member never gets the track they seeded
    And the join DM states that the member's name appears in the credits
    And the join DM does not mention a second account

  Scenario: The help explains pause offers, step in, and a second account
    Given a participant who uses the help command
    Then the help says that pause stops new offers and keeps the current track
    And the help says that step in asks first for an extra editor
    And the help says that a second account counts only after the host links it

  Scenario: A join after the lock names the host add
    Given an event whose participants are fixed
    When a guild member uses the join command
    Then the bot says that no signup event is open
    And the bot tells the member to ask the host to add them
    When the member sends a seed in a direct message
    Then the bot says that no active swap event takes the seed
    And the bot tells the member to ask the host to add them

  Scenario: A member who presses nothing keeps the maximum
    Given a member who reads the join DM of a flexible event
    When the member presses no button
    Then the app records the maximum as the claim cap of the member
    And the app records no change in the audit log

  Scenario: The lower limit picker lists every cap up to the maximum
    Given a flexible classic event with 8 editing rounds
    And a member who sees the join DM
    When the member presses "Set a lower limit"
    Then the bot lets the member pick each cap from 1 to 8
    And the picker names the smallest and the largest cap
    And the picker has an "Other number…" option

  Scenario: A picker choice sets the claim cap one time
    Given a member who sees the claim cap picker
    When the member picks the cap 3
    Then the app records the cap 3 one time
    And the bot says that the member edits at most 3 tracks

  Scenario: The other number form sets the claim cap one time
    Given a member who sees the claim cap picker
    When the member presses "Other number…"
    Then the bot opens one form with one number field
    When the member sends the number 5
    Then the app records the cap 5 one time
    And the bot says that the member edits at most 5 tracks

  Scenario: The claim cap form refuses a number above the maximum
    Given a flexible classic event with 8 editing rounds
    When a member sends the number 12 in the claim cap form
    Then the app does not change the claim cap
    And the bot names the maximum of 8

  Scenario: The claim cap form refuses text
    Given a member who sends a word in the claim cap form
    Then the app does not change the claim cap
    And the bot asks for a whole number in the allowed range

  Scenario: An old timezone button changes nothing
    Given a member who presses a timezone button from an earlier message
    Then the app does not change the member
    And the bot answers that every time shows in the local time of the member

  Scenario: A queue join skips the claim cap step
    Given a queue event that is open for signups
    When a guild member uses the join command
    Then the app records the host claim cap for the member
    And the DM says that the host sets how many tracks the member edits

  Scenario: A member signs up before Round 1 opens
    Given an event draft with no open round
    When a guild member uses the join command
    Then the app records the member as signed up
    And the bot sends one DM that says Round 1 has not started
    And the DM says that the bot tells the member when Round 1 starts
    And the DM states the three rules and the second-account rule

  Scenario: A seed before Round 1 opens waits for the round
    Given a member who signed up before Round 1 opens
    When the member sends a seed file in a DM
    Then the app does not store the file
    And the bot answers that Round 1 has not started
    And the answer says that the bot tells the member when Round 1 starts

  Scenario: An early signup hears when Round 1 opens without a pack
    Given a member who signed up before Round 1 opens
    And a member whose seed the host added before Round 1 opens
    And an event draft with no starter pack
    When the host opens Round 1 and sets the seed deadline
    Then the bot sends the signed-up member one DM that Round 1 started
    And the DM names the action and the deadline as a Discord timestamp
    And the bot sends the seeded member one DM that the seed is already in

  Scenario: The host opens Round 1 with the pack
    Given a member who signed up before Round 1 opens
    And an event draft with a starter pack
    When the host opens Round 1 and sets the seed deadline
    Then the bot sends the pack to the member one time
    And the pack message says that Round 1 started and names the deadline

  Scenario: A signup with no Round 1 track is dropped at the roster lock
    Given an event with a signup that sent no Round 1 track
    When the host locks the roster
    Then the app removes that signup from the swap
    And the bot sends that person one DM
    And the DM says that Round 1 closed without their track
    And the DM tells the person to ask the host to help

  Scenario: The host locks the roster
    Given an event with 8 seeded participants and 2 unseeded signups
    When the host closes Round 1 and locks the roster
    Then the 8 seeded participants become active
    And the app removes the 2 unseeded signups from the swap
    And the bot sends each removed signup one DM
    And Round 1 is closed
    And no new seeds are accepted until the host reopens Round 1

  Scenario: The host cannot lock fewer than two seeds
    Given an event with one seeded participant
    When the host closes Round 1
    Then the app refuses the close
    And Round 1 stays open
    And the host can invite another seed or cancel the event

  Scenario: A late seed waits for host approval
    Given an event whose seed deadline has passed
    And Round 1 is still open
    When a new guild member submits a seed
    Then the app holds the seed
    And the bot tells the member that the host must approve it
    And the host can accept or reject the seed before the host closes Round 1

  Scenario: A second seed replaces the first before the deadline
    Given a seeded participant
    And an open Round 1 before the seed deadline
    When the participant submits another seed
    Then the app keeps the same track code and owner
    And the app replaces version 1
    And the app keeps the old file in the host vault
    And the app records the replacement in the audit log

  # R3 S1, D-117: the first messages state the drop rule.
  Scenario: The first messages say that a signup with no track is dropped
    Given a person who joins or signs up early
    When the bot sends the join message or the Round 1 start message
    Then the message states that a person with no track when Round 1 closes is not in the swap

  # D-124: the command answers the real phase, never a phase from another state.
  Scenario: The join command names the real phase
    Given a participant who is already in the event
    When the participant uses the join command again
    Then the bot names the current phase: Round 1 open, a round arrived, the queue running, or paused
    And the bot points to the status command
    And a paused signup keeps the seed ask and its deadline

  # R5 participant S1: the queue has no rounds.
  Scenario: A queue late-seed refusal names joining
    Given a queue event with a held late seed
    When the host rejects the late seed
    Then the bot says that the person is not in the swap when joining closes
    And the bot does not name Round 1

  # D-124: reopen reports the draft plan it sets aside.
  Scenario: Reopen Round 1 reports the draft plan it voids
    Given a classic event in schedule review with a draft plan
    When the host reopens Round 1
    Then the app voids the plan and reports the plan version
    And the host app asks for the confirmation first

  # R3 S3: the outbox key is the file, not the text of the receipt.
  Scenario: Join after a seed names the replace window
    Given a participant whose seed is in while Round 1 is open
    When the participant uses the join command
    Then the bot says that the seed is in
    And the bot names the time until which a new file replaces the seed
    And the bot does not tell the participant to wait for the start

  Scenario: A file from a stranger before Round 1 names the join command
    Given an event in which Round 1 has not opened
    When a person who did not join sends a file to the bot
    Then the bot tells the person to use the join command in the server first

  Scenario: Every new seed file gets its own receipt
    Given a participant who sends two seed files with the same name
    When the app stores each file
    Then the bot sends one receipt for each file
    And the receipt for a second late file states that it replaces the file before

  Scenario: A participant replaces a seed after the deadline
    Given a seeded participant
    And an open Round 1 after the seed deadline
    When the participant submits another seed
    Then the app refuses the replacement
    And the app keeps the first seed
    And the bot states that the Round 1 deadline passed

  # D-051: a leave is immediate after one explicit confirmation. Only the
  # host can start a return, and only the person's confirm completes it.

  @leave
  Scenario: The leave command shows a warning first
    Given an active participant
    When the participant uses the leave command
    Then the bot answers with an ephemeral warning and a Confirm button
    And the app does not change the membership

  @leave
  Scenario: A DM with a file or a prompt carries a Leave button
    Given an active participant
    When the bot sends an offer, a track file, a reminder, or a deadline prompt
    Then the DM carries a Leave button

  @leave
  Scenario: The Leave button shows the same warning
    Given an active participant
    When the participant presses the Leave button on a DM
    Then the bot answers with an ephemeral warning and a Confirm button
    And the bot does not send a DM

  @leave
  Scenario: The warning states every consequence
    When the bot shows the leave warning
    Then the warning states that work that was not sent is lost
    And the warning states that a held track goes on to the next person
    And the warning states that the seed and the past credits of the participant stay
    And the warning states that the participant gets the reveal message at the end
    And the warning states that the bot sends nothing else before the reveal
    And the warning states the 15-minute confirm window

  @leave
  Scenario: A leaver asks the host to restore them
    Given a participant who left the event
    When the participant presses Ask the host to restore me on the leave receipt
    Then the app opens one host decision to restore the participant
    And the app writes one audit entry
    And the host gets one alert
    When the participant presses the button again
    Then the app opens no second decision

  @leave
  Scenario: A participant leaves while holding a track
    Given a participant who claimed a track
    When the participant confirms the leave within 15 minutes
    Then the app skips the track as seen
    And the track returns to the pool unchanged
    And the app records the participant as left

  @leave
  Scenario: A leave before a claim does not count as seen
    Given a participant with an offer that is not claimed
    When the participant confirms the leave
    Then the app skips the offer as not seen

  @leave
  Scenario: A leave starts the fill-in flow
    Given a participant who holds a track in an open round
    When the participant confirms the leave
    Then the app starts the fill-in flow of the event for the stranded slot
    And the app alerts the host

  @leave
  Scenario: An expired confirmation does nothing
    Given a leave warning that the bot showed more than 15 minutes ago
    When the participant presses Confirm
    Then the app does not change the membership
    And the bot answers that the confirmation expired and names Leave event and the leave command

  @leave
  Scenario: A confirmed leave ends with one leave DM
    Given an active participant
    When the participant confirms the leave
    Then the bot sends the DM "You left the swap. The bot will not message you again."
    And the bot sends no other DM to the participant

  @leave
  Scenario: A leaver gets no more event DMs
    Given a participant who left the event
    When the app sends offers, reminders, or prompts
    Then the app cancels every unsent DM to the leaver with an audit entry
    And the app sends no event DM to the leaver
    But the host can send one restore invitation

  @leave
  Scenario: A leaver gets an ephemeral answer to a command
    Given a participant who left the event
    When the participant uses a swap command
    Then the bot answers with an ephemeral message
    And the bot does not send a DM

  @leave
  Scenario: A leaver who sends a file gets one direct answer
    Given a participant who left the event
    When the participant sends a file to the bot
    Then the bot sends one answer to that message
    And the app does not store the file

  @leave
  Scenario: Future planned turns of a leaver become gaps
    Given a participant who left the event
    When the host opens the next round
    Then the app sends no offer for the planned turns of the leaver
    And the app does not make a new plan

  @leave
  Scenario: A leaver keeps past credits
    Given a participant who submitted an edit and then left the event
    When the host triggers the reveal
    Then the credits show the name of the leaver

  @leave
  Scenario: A seed stays when the owner leaves before the roster lock
    Given a seeded participant
    When the participant leaves before the roster lock
    And the host locks the roster and makes the plan
    Then the plan keeps the seed of the leaver
    And each active participant gets one track in each round

  @leave
  Scenario: The host marks a participant as left
    Given an active participant
    When the host marks the participant as left and confirms two times
    Then the app applies the same leave as the participant leave
    And the audit log names the host as the actor

  @leave
  Scenario: The host restore needs the consent of the person
    Given a participant who left the event
    When the host restores the participant and confirms two times
    Then the bot sends one DM with "Confirm" and "Decline" buttons
    And the participant stays left until the participant presses Confirm

  Scenario: The restore DM follows the event mode
    Given a queue event and a participant who left
    When the bot sends the restore DM
    Then the DM does not promise planned turns
    And the DM says that Confirm brings offers again

  # D-117/R9-6: a pre-lock return with no seed keeps the seed ask.
  Scenario: A pre-lock restore of a no-seed person keeps the seed ask
    Given a person with no Round 1 track who returns before the roster lock
    When the restore completes
    Then the restore message asks for a seed
    And the message names the seed deadline

  # D-127/R9-2: a withdrawn invitation never reaches the person.
  Scenario: The host withdraws an unsent restore invitation
    Given a restore invitation that waits in the outbox
    When the host withdraws the invitation
    Then the app cancels the invitation

  @leave
  Scenario: A confirmed restore starts at the next round
    Given a participant who pressed Confirm on the restore DM
    When the host opens the next round
    Then the participant gets the planned turns of that round
    And a turn that the leave skipped stays skipped

  @leave
  Scenario: A declined restore keeps the participant out
    Given a participant who pressed "Decline" on the restore DM
    Then the participant stays left
    And the bot sends no DMs unless the host asks again

  @leave
  Scenario: A mistaken removal can be undone
    Given a removed participant who submitted an edit
    When the host restores the participant
    Then the participant returns to the active roster
    And every seen track stays seen
    And the participant never receives a seen track again
    And the audit log records the host restore

  @leave
  Scenario: A restore invitation expires after 7 days
    Given a participant who left the event
    And the host asked the participant to return 7 days ago
    When the participant presses Confirm
    Then the participant stays left
    And the app records the expired restore
    And the host can ask again

  @leave
  Scenario: A restore in schedule review voids the draft plan
    Given an event in schedule review with a draft plan
    And a participant left before the roster locked
    When the host restores the participant and the participant confirms
    Then the draft plan is void
    And the host must generate the schedule again
    And the audit log records the change

  Scenario: A no-pack event opens without a pack
    Given an event draft with no starter pack
    When the host opens the seed round
    Then the app enters the seed round without a pack file
    And the bot posts seed instructions without a pack

  Scenario: Two late seeds never share a track code
    Given signup is open after the seed deadline
    When two people send a seed
    Then the app holds both seeds for host review
    And each late seed gets a different track code

  Scenario: The roster lock waits for late seed decisions
    Given an event signup with a pending late seed
    When the host tries to lock the roster
    Then the app refuses the lock
    And the app tells the host to accept or reject the late seed first

  Scenario: A running queue event takes no new seeds
    Given an active queue event
    When a new member sends a seed
    Then the app refuses the seed
    And the bot does not hold the seed for review
    And the bot tells the member that the event takes no new seeds

  Scenario: A signup without a seed stores the Discord name
    Given an open event in the join phase
    When a guild member signs up and sends no seed
    Then the app stores the Discord name of the member
    And the app does not use the Discord ID of the member as the name

  Scenario: A signup without a Discord name gets a unique neutral name
    Given an open event in the join phase
    When two guild members sign up and Discord sends no name
    Then the app stores the names "Unnamed participant 1" and "Unnamed participant 2"
    And the app does not use a Discord ID as a name

  Scenario: The join bounds follow the editing rounds
    Given a flexible classic event with 12 editing rounds
    When a guild member uses the join command
    Then the bot says that the member edits up to 12 tracks
    And the bot says that the lowest claim cap is 1
    When the member presses "Set a lower limit"
    Then the picker lists each cap from 1 to 12

  Scenario: A seed above the limit is refused
    Given a swap that accepts 8 MiB
    When a member sends a seed of 9 MiB
    Then the app refuses the seed
    And the bot states the size of the seed and the limit of the event
    And the bot tells the member to send a smaller file
    And the app does not store the seed

  Scenario: A seed of the wrong kind gets one sentence
    Given an event whose allowlist names module and audio files
    When a member sends an executable file as a seed
    Then the app refuses the seed
    And the bot states that the event does not take that file type
    And the bot names the file types that the event takes
    And the app does not store the seed

  Scenario: A join with a pack asks for the seed in the pack message
    Given a seed round that is open with a starter pack
    When a person joins with the join command
    Then the bot sends the pack message
    And the pack message asks for the seed
    And the join message states that the starter pack arrives in the same chat

  Scenario: A seed cancels the queued pack message
    Given a person who joined during the seed round with a pack
    And the pack message is still in the outbox
    When the person sends a seed
    Then the bot cancels the pack message
    And the bot sends the seed receipt
    And the bot does not ask for that seed again

  Scenario: A reconnect does not send the starter pack twice
    Given a person who received the starter pack
    When the bot reconnects
    Then the bot sends no second starter pack

  # D-058/D-125: removal is not a leave, and only the host can add back.
  Scenario: A removed person reads the removal truth and is not offered a restore
    Given a participant that the host removed
    When the person uses the join command
    Then the answer says that the host removed them
    And the answer says that only the host can add them back
    And the answer does not say that the person left
    When the person sends a file
    Then the bot does not store the file
    And the answer offers no restore ask

  Scenario: A removed person cannot ask for a restore
    Given a participant that the host removed
    When the person presses an old restore button
    Then the app raises no restore card
    And the answer says that only the host can add them back

  # D-125: the pack review ask closes with the first step.
  Scenario: The pack review ask is disabled after the first step closes
    Given a seed that the host has not reviewed
    When the host closes Round 1
    Then the app refuses the ask for a new seed
    And the refusal says to reopen Round 1 first
    And the host can still keep the seed

  # D-125: the starter pack is public, and a file join still gets it once.
  Scenario: The starter pack is posted in the announcement channel
    Given an event with a starter pack
    When the host opens joining
    Then the bot posts the starter pack in the announcement channel
    And the post tells people to run the join command

  Scenario: A person who joins by file still gets the starter pack once
    Given an open event with a starter pack
    When a person sends a seed file without the join command
    Then the person joins the event
    And the bot sends the starter pack in the direct messages
    When the person uses the join command
    Then the bot sends no second starter pack


  Scenario: The host removes a participant (kick)
    Given a participant who holds a claimed track in an open round
    When the host removes the participant with a reason
    Then the app revokes the turn and the track waits for its next editor unchanged
    And the seed and the edits of the participant stay in the album
    And the participant gets one message that the host removed them
    And the host can restore the participant

  Scenario: The host bans a participant during the event
    Given a participant who holds a claimed track in an open round
    When the host bans the participant for this event
    Then the person is on the block list for this event
    And the app revokes the turn and keeps the seed and the edits
    And the participant is removed from the event
    And the participant gets one message that the host removed them
    And the event log records the ban, its scope, and the host note

  Scenario: A ban covers every linked account of the person
    Given a participant with a second account that the host linked
    When the host bans the second account
    Then both accounts are on the block list
    And both accounts are removed from the event

  Scenario: The host chooses whether the credits name a banned person
    Given the host bans a participant and chooses to hide the name
    When the host reveals the event
    Then every public credit for that person says "Removed participant"
    And the Blocked people card in Settings shows the real name

  Scenario: The host blocks a person in advance with a pasted link
    Given a person who is not in the server yet
    When the host pastes the Discord profile link of the person and blocks them for every event
    Then the block list shows the person for every event
    And a typed name that is not an ID blocks nobody

  # D-125: a block covers this event unless the host chooses every event.
  Scenario: A block defaults to this event
    Given a person who is in this event
    When the host blocks the person without a scope choice
    Then the block covers this event only
    And the host can choose to block the person in every event

  Scenario: A blocked person cannot join or store a seed
    Given a person on the block list of the open event
    When the person uses the join command
    Then the bot answers "You cannot join this swap. Ask the host if you think this is a mistake."
    And the bot sends no direct message
    When the person sends a seed file in a direct message
    Then the bot stores no file

  Scenario: A blocked person gets no other answer
    Given a person on the block list for every event
    When the person uses any other command or presses any button of the bot
    Then the bot answers with the neutral sentence
    When the person sends a file in a direct message
    Then the bot gives no answer and does not download the file

  Scenario: A block for one event does not touch another event
    Given a person on the block list of one event
    When the person joins another event
    Then the person joins that event

  Scenario: A blocked person never gets a track
    Given a block on an account that is still in the event
    When a round opens
    Then the planned turn of that account is an empty spot
    And no offer, fill-in offer, or batch offer goes to that account

  Scenario: The host cannot add a blocked person
    Given a person on the block list for every event
    When the host adds the person to the event
    Then the app refuses and says that the person is on the block list

  Scenario: A blocked person cannot be restored until the host unblocks them
    Given a banned participant
    When the host restores the participant
    Then the app refuses and says to unblock them first
    When the host unblocks the participant and restores them
    Then the participant is active again

  Scenario: The host unblocks a person
    Given a person on the block list for every event
    When the host unblocks the person
    Then the person can join a new event

  Scenario: The host adds a person before joining opens
    Given a draft event
    When the host adds a guild member without a seed
    Then the app records the member as signed up
    And the bot sends one welcome that says joining has not opened

  Scenario: The host adds a person with a seed before joining opens
    Given a draft event
    When the host adds a guild member with a seed file
    Then the app records the member as seeded
    And the app records the track and the file
    And the audit log names the host who added them

  Scenario: The host adds a person after joining closes
    Given a schedule review event
    When the host adds a guild member without a seed
    Then the app records the member as a fill-in
    And the draft schedule stays as it is

  Scenario: The host adds a person to a queue event before it starts
    Given a queue event in schedule review
    When the host adds a guild member with a seed file
    Then the app records the member as an active participant
    And the queue offers the new track when it starts

  Scenario: The host cannot add a person who is in another open event
    Given a guild member in another open event
    When the host adds the member to this event
    Then the app refuses and names the other event

  Scenario: The host adds a seed for a signed-up person
    Given a signed-up person
    When the host adds a seed for the person
    Then the person becomes seeded
    And the audit log names the host

  Scenario: Queue mode names joining, never Round 1
    Given a queue event before joining opens
    When a member signs up, joining opens, and joining closes
    Then each message to the member names joining
    And no message to the member names Round 1

  Scenario: The first messages say that a direct download link works
    Given an open event in the join phase
    When a member joins
    Then the join message says once that a direct download link works for a big file
