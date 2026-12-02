@v1 @join
Feature: Joining and seeding
  A participant joins by submitting a seed track.
  A signup without a seed does not make a participant.

  Scenario: A guild member joins by submitting a seed
    Given an open event in the join phase
    When a guild member submits an allowed seed file and accepts the rules
    Then the app records the member as seeded
    And the bot sends a receipt that names the track and how to replace the seed
    And the seed is not visible to other participants

  @pending
  Scenario: A signup without a seed is provisional
    Given a guild member who accepts the rules but submits no seed
    When the seed deadline passes
    Then the member does not become a participant
    And the app marks the member as a fill-in by default

  @pending
  Scenario: The DM handshake gates joining
    Given a guild member who starts the join flow
    When the bot tests a direct message
    Then the member must receive the test message
    And the app stores the DM channel ID

  @pending
  Scenario: Blocked DMs use a private thread
    Given a guild member who cannot receive direct messages
    When the join flow tests direct messages
    Then the bot offers a host-approved private thread
    And the host sees the member on the delivery-risk list
    And the member cannot join until the fallback is approved

  Scenario: Signup collects scheduling inputs
    Given a guild member who joins
    Then the app records the display name of the member
    And the app records the timezone of the member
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
    And the join DM says that a second account counts only after the host links it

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

  Scenario: The member keeps the timezone with Skip
    Given a member who sees the region buttons from the status message
    When the member presses Skip
    Then the app keeps the current timezone for the member
    And the bot names that timezone

  Scenario: The member picks a timezone by region and zone
    Given a member who sees the region buttons from the status message
    When the member presses a region and then a zone
    Then the app records the timezone

  Scenario: An async join skips the claim cap step
    Given an async event that is open for signups
    When a guild member uses the join command
    Then the app records the host claim cap for the member
    And the DM says that the host sets how many tracks the member edits

  @pending
  Scenario: The host opens Round 1 with the pack
    Given an event draft with a required starter pack
    When the host opens Round 1 and sets the seed deadline
    Then the app enters the seed round
    And the bot sends the pack to every pre-signup
    And the bot posts the seed instructions in the channel
    And a seed sent before the deadline becomes one track for that participant

  Scenario: A signup without a seed becomes a fill-in at the lock
    Given an event with an unseeded signup
    When the host locks the roster
    Then the bot sends that member one DM that names the fill-in role
    And the DM says that the member sends no seed
    And the DM says that a track may arrive when no one else can take it
    And the DM says to ignore a seed ask in the starter pack

  Scenario: The host locks the roster
    Given an event with 8 seeded participants and 2 unseeded signups
    When the host closes Round 1 and locks the roster
    Then the 8 seeded participants become active
    And the 2 unseeded signups become fill-ins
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

  @pending
  Scenario: A participant replaces a seed after the deadline
    Given a seeded participant
    And an open Round 1 after the seed deadline
    When the participant submits another seed
    Then the app refuses the replacement
    And the bot explains that the seed deadline has passed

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
    And the bot answers that the confirmation expired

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

  @pending
  Scenario: A rejoin with replan needs the event option
    Given a host who enabled rejoin-with-replan
    When a leaver asks to return
    Then the app creates a new plan version
    And the app re-seals the schedule
    And the app shows the change in the audit log

  Scenario: A no-pack event opens without a pack
    Given an event draft with the starter pack type none
    When the host opens the seed round
    Then the app enters the seed round without a pack file
    And the bot posts seed instructions without a pack
    And the app refuses a pack file

  Scenario: The starter pack type controls the seed round
    Given an event draft
    When the host sets the starter pack type
    Then the app accepts template and samples, samples only, reference track, or none
    And the app refuses any other type
    And a starter pack is required unless the type is none

  Scenario: A reference track event asks for the style, not the audio
    Given an event with the starter pack type reference track
    When the host opens the seed round
    Then the bot tells participants to make a track in the style of the reference track
    And the bot tells participants not to use the audio of the reference track

  Scenario: A late async seed waits for host review
    Given an active async event with late seeds on
    And the host set a claim cap
    When a new member sends a seed
    Then the app holds the seed for host review
    And the host sees that the seed adds one track and one participant
    And the host sees the minimum editor quota for the late track

  Scenario: The late track gets a minimum editor quota
    Given an accepted late seed in an async event with a claim cap
    When the queue sends offers
    Then the queue offers the late track before older tracks while it is below the minimum
    And the late joiner gets one extra claim

  Scenario: Two late seeds never share a track code
    Given signup is open after the seed deadline
    When two people send a seed
    Then the app holds both seeds for host review
    And each late seed gets a different track code

  Scenario: A late seed is refused when the claim capacity is full
    Given an async event where every active participant is at the claim cap
    When the host reviews a late seed
    Then the app reports that no participant can claim another track
    And the app refuses to accept the late seed
    And the host can reject the seed
    And the bot tells the person that the seed is rejected and that they need to do nothing more

  Scenario: A paused or cooling-down participant does not count for the late track
    Given an async event with a claim cap, a paused participant, and a participant in cooldown
    When the host reviews a late seed
    Then the app counts only the people who can claim
    And the app refuses the seed when too few people remain

  Scenario: The roster lock waits for late seed decisions
    Given an event signup with a pending late seed
    When the host tries to lock the roster
    Then the app refuses the lock
    And the app tells the host to accept or reject the late seed first

  Scenario: The reveal waits for late seed decisions
    Given an active async event with a pending late seed
    When the host tries to reveal the event
    Then the app refuses the reveal
    And the app tells the host to accept or reject the late seed first

  Scenario: Late async seeds can be disabled
    Given an active async event with late seeds off
    When a new member sends a seed
    Then the app refuses the seed
    And the bot does not hold the seed for review
    And the bot tells the member that the event takes no new seeds

  @pending
  Scenario: The starter pack is required with a review
    Given an event with a starter pack
    When a participant submits a seed that adds an unknown sample
    Then the app flags the seed in the pack report
    And the app does not reject the seed automatically
    And the host can accept or reject the seed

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

  @pending
  Scenario: A seed above the limit is refused
    Given a swap that accepts 8 MiB
    When a member sends a seed of 9 MiB
    Then the app refuses the seed
    And the bot states that the seed is larger than the event allows
    And the bot tells the member to send a smaller file
    And the app does not store the seed

  @pending
  Scenario: A seed of the wrong kind gets one sentence
    Given an event whose allowlist names module and audio files
    When a member sends an executable file as a seed
    Then the app refuses the seed
    And the bot states that the seed file is not allowed
    And the bot tells the member to check the format and the size
    And the app does not store the seed

  @pending
  Scenario: A join with a pack asks for the seed in the pack message
    Given a seed round that is open with a required starter pack
    When a person joins with the join command
    Then the bot sends the pack message
    And the pack message asks for the seed
    And the join message states that the pack asks for the seed
    And the pack message comes before the seed receipt

  @pending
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

  # D-110: kick, ban, and block people in advance (REQ-JOIN-008).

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

  @pending
  Scenario: The host adds a person to a queue event before it starts
    Given a queue event in schedule review
    When the host adds a guild member with a seed file
    Then the app records the member as seeded
    And the queue can start with the new track

  @pending
  Scenario: The host cannot add a person who is in another open event
    Given a guild member in another open event
    When the host adds the member to this event
    Then the app refuses and names the other event

  Scenario: The host adds a seed for a signed-up person
    Given a signed-up person
    When the host adds a seed for the person
    Then the person becomes seeded
    And the audit log names the host
