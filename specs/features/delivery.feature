@v1 @delivery
Feature: Claim and submit delivery
  The bot is transport.
  The local store is the system of record.

  Scenario: A claimed offer delivers one file
    Given a participant with an offer for track S7F3A
    When the participant claims the offer
    Then the bot sends one file named S7F3A with the current extension
    And the file contains no holder name and no version number
    And the app records the delivery time

  Scenario: A submission is stored before the CDN URL expires
    Given a participant who sends a file to the bot
    When the bot receives the attachment
    Then the app downloads the bytes immediately
    And the app computes the hash and size
    And the app stores the file in the event library
    And the bot sends a receipt

  Scenario: A resubmission keeps every version
    Given a participant who already submitted a valid file
    When the participant submits a new file before the deadline
    Then the new file becomes the current version
    And the app keeps the earlier version in the track history
    And the bot confirms which version is current

  Scenario: A blocked DM uses a private thread
    Given a participant with a claimed track
    And the host turned on the private-thread fallback
    When the bot cannot send a direct message
    Then the bot creates or uses one private thread for the participant
    And the bot sends the file there
    And the audit log records the fallback

  Scenario: A participant skips after claiming
    Given a participant who claimed a track
    When the participant taps Skip
    Then the track returns unchanged
    And the app records the pair as seen
    And the participant can leave the event
    And the host sees the skip

  Scenario: A skip from the card asks before it burns the turn
    Given a participant who claimed a track and sees the track card
    When the participant presses Skip on the card
    Then the bot asks for a confirmation
    And the confirmation says that the turn is burned
    And the confirmation says that the track goes on to the next person
    And the confirmation says that work not sent is lost
    When the participant keeps the track
    Then the track stays with the participant

  Scenario: An expired offer does not mark the pair seen
    Given a participant who does not claim an offer
    When the offer expires
    Then the track returns to the pool
    And the app does not record the pair as seen
    And the app offers that track to that participant again only when no other person can take it
    And the app offers the track to another eligible participant

  Scenario: A file above the cap is refused
    Given a participant who holds a claimed track
    When the participant sends a file larger than 20 MiB
    Then the bot refuses the file before the download
    And the bot names the file size and the limit
    And the track stays claimed

  Scenario: A participant with no assignment cannot submit
    Given a participant with no active offer or claimed track
    When the participant sends a file to the bot
    Then the bot does not store the file as an assignment
    And the bot explains that no active track exists

  Scenario: A receipt names the next action
    Given a valid submission
    When the app stores the file
    Then the bot sends a receipt
    And the receipt states the current version and the next expected action
    And the receipt does not name another participant or a track code

  Scenario: The host opens the next round
    Given a classic event with every assignment resolved
    When the host opens the next round
    Then the app creates one offer for each planned participant
    And the app does not open another round
    And the app records the round in the audit log

  Scenario: An offer DM carries buttons for that offer
    Given a participant with an open offer
    When the bot sends the offer DM
    Then the offer names the deadline
    And the DM carries a Claim button, a Skip button, a "What happens?" button, and a "Leave event" button
    And the Claim button claims only that offer
    And the Skip button skips only that offer
    And the "What happens?" answer states that a skipped offer can come back later

  Scenario: An old offer button changes nothing
    Given a participant with an offer button from an offer that ended
    When the participant presses that button
    Then the app does not change an assignment
    And the bot states that the offer ended

  Scenario: A blocked reveal DM uses a private thread
    Given a participant with a blocked direct message
    When the host presses Reveal
    Then the bot sends one reveal DM in one host-approved private thread

  Scenario: A repeated receipt is one message
    Given a participant who sent a seed
    And the bot sent the seed receipt
    When the bot reconnects and reads the same seed message again
    Then the outbox holds one seed receipt for that participant
    And the participant gets one direct message

  Scenario: A late accepted file gets a receipt that says the track goes on
    Given an overdue track with an open host decision
    And the participant sends a file after the deadline
    When the app stores the file
    Then the bot sends one receipt
    And the receipt states that the file is in
    And the receipt states that the file was late and the track goes on

  Scenario: A late file counts and the host sees it marked late
    Given an overdue track with an open host decision
    When the participant sends a file before the round moves on
    Then the receipt states that the file arrived late and counts
    And the app marks the turn as late for the host

  Scenario: A swap command gets one ephemeral answer before the DM
    Given an active participant
    When the participant uses a swap command other than the leave command
    Then the bot answers the command once with an ephemeral message
    And the bot sends the answer by DM

  Scenario: A Claim, Skip, or extension button gets one ephemeral answer before the DM
    Given an active participant with an offer or a claimed track
    When the participant presses a Claim, Skip, or extension button
    Then the bot answers the press once with an ephemeral message
    And the bot sends the answer by DM

  Scenario: A participant reads every time in their own timezone
    Given an event with deadlines
    When the bot sends a message that states a time
    Then the message shows the time as a Discord timestamp
    And the message shows no raw epoch and no time labelled UTC

  Scenario: The claim command acts on the open offer
    Given a participant with one open offer
    When the participant uses the claim command
    Then the app claims that offer
    And the participant does not type a track code

  Scenario: The skip command acts on the turn that the participant holds
    Given a participant with one claimed track
    When the participant uses the skip command
    Then the app skips that track after the claim
    And the track counts as seen for that participant

  Scenario: A claim or skip command without an open turn says so
    Given a participant with no open offer and no claimed track
    When the participant uses the claim command
    Then the bot answers that the participant has no open offer
    When the participant uses the skip command
    Then the bot answers that the participant has no open offer
    And the second command gets its own answer

  Scenario: The private thread tells the person to mention the bot with a file
    Given a participant with a blocked direct message
    When the bot sends a message that asks for a file in the private thread
    Then the message tells the participant to mention the bot in the same message as the file
    And a message that does not ask for a file has no mention line

  # R5 participant M4: a track card and a claim-cap answer are file asks.
  Scenario: A track card in the private thread mentions the bot
    Given a participant with a claimed track in a private thread
    When the bot sends the track card in the thread
    Then the card tells the participant to mention the bot in the same message as the file

  Scenario: Every file ask in the private thread mentions the bot
    Given a participant in a private thread
    When the bot asks for a claim cap or for a seed in the thread
    Then each file ask tells the participant to mention the bot in the same message as the file

  Scenario: A participant sends a file in the private thread by mentioning the bot
    Given a participant with a private thread
    When the participant sends a file in a thread message that mentions the bot
    Then the bot reads the file like a file in a DM

  # D-123: a link is the route for a big file when DMs are closed.
  Scenario: A link in the private thread counts like a DM link
    Given a participant with a private thread
    When the participant sends a thread message that mentions the bot and holds only a link
    Then the bot reads the link like a link in a DM
    And the bot does not move the read position of the DM

  # D-124: a link sent while the app is off is not lost.
  Scenario: A link in the private thread is read after a restart
    Given a participant with a private thread and a claimed track
    When the participant sends a link in a thread message that mentions the bot while the app is off
    Then the bot reads the link at the next start
    And the link does not move the read position of the DM

  Scenario: A thread message with no visible file gets one hint
    Given a participant with a private thread
    When the participant sends a thread message in which the bot sees no file
    Then the bot sends one hint to send the file or the link alone with the mention
    And the bot sends no second hint for a later message on the same day
    And the bot sends a new hint for a message on a later day
    And the bot does not answer in another channel

  # D-122: a text DM is not silent.
  Scenario: A text DM gets one hint a day
    Given a person who sends the bot a DM with text and no file
    When the person sends more text on the same day
    Then the bot sends one hint that names the help command
    And the bot sends a new hint for a text DM on a later day
