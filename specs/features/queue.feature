@v1 @queue
Feature: Queue mode per-person queue
  Queue mode uses one global queue.
  It does not use participant groups.

  Scenario: An offer does not deliver a file
    Given a ready participant with no current track
    And an eligible track in the pool
    When the bot offers the track
    Then the participant receives the claim deadline
    And the participant does not receive the file
    And the seen ledger does not change

  Scenario: A claim delivers the file and starts the deadline
    Given an offer with the default 24-hour claim window
    When the participant claims the offer
    Then the bot sends the file
    And the app records the pair as seen
    And the edit deadline starts at the claim time
    And the message tells the participant to send the edited file before the deadline

  Scenario: An expiry returns the track without a seen mark
    Given an offer that the participant does not claim within 24 hours
    When the claim window ends
    Then the track returns to the pool
    And the app does not mark the pair as seen
    And the app starts no cooldown
    And the app offers that track to that participant again only when no other person can take it

  Scenario: The bot reminds the participant to claim
    Given an offer with 12 hours left in the claim window
    When the reminder time arrives
    Then the bot sends one claim reminder
    And the bot does not send another claim reminder

  Scenario: The host starts and stops the queue explicitly
    Given a locked queue roster in which every participant has a track
    When the host starts the queue
    Then the app freezes the claim and edit windows
    And the app opens the first release wave
    And no timer changes the roster or the policy
    When the host stops the queue
    Then the app sends no further offer

  # D-122: the queue has no expected-tracks number.
  Scenario: The queue starts with the tracks that arrived
    Given a locked queue roster
    And a participant with a track left after the roster lock
    When the host starts the queue
    Then the app starts the queue with every track that arrived
    And the track of the person who left goes to the other participants
    When an active participant has no track
    Then the app refuses the start
    And the error names the participant
    And the error tells the host to remove the participant or to reopen joining

  Scenario: The host sees the next batch that has not gone out
    Given a started queue
    And the start sent batch 1
    When the host opens mission control
    Then the queue card names batch 2 and its release time
    When the release sends batch 2
    Then the queue card names batch 3

  # R5 participant M3: a link merges the seen and own-track sets.
  Scenario: A linked pair does not stall the queue
    Given a queue event with two linked accounts and two seeds
    When the host starts the queue
    Then the wave ends without an own-track error
    And neither linked account gets the other account's seed
    And a later wave still goes out

  # D-124: the reveal waits for the queue or the host stop.
  Scenario: The queue reveal waits for the queue
    Given a started queue with tracks that can still take an editor
    When the host publishes the reveal
    Then the app refuses the publish
    And the app names the tracks that are still out
    When the host stops the queue
    Then the host can publish the reveal

  # D-124/D-125: a finished queue with every track settled can publish.
  Scenario: The host triggers a finished queue reveal
    Given a queue with every track settled and no open turn
    When the host publishes the reveal
    Then the app publishes the reveal

  # D-124/D-125: a stopped queue with no open turn can publish.
  Scenario: The host triggers a stopped queue reveal
    Given a queue that the host stopped and no open turn
    When the host publishes the reveal
    Then the app publishes the reveal

  # D-124: a queue that is not done blocks the reveal.
  Scenario: A queue reveal waits for the queue
    Given a queue that is not done and no open turn
    When the host publishes the reveal
    Then the app refuses the publish

  # D-126: the queue is over after the reveal.
  Scenario: The queue reads as done after the reveal
    Given a queue that the host stopped and the reveal is published
    When the host reads the queue page
    Then the queue reads as done
    And the queue names no next batch

  # D-126/R9-3: a stop during a pause names no absolute deadline.
  Scenario: The stop DM during a pause names no deadline
    Given a started queue with a claimed turn and an offered turn
    When the host pauses the event and stops the queue
    Then each open turn gets a stop message
    And each message says that the deadline moves with the resume
    And no message names an absolute deadline

  Scenario: A stop after the claim window does not name a past time
    Given a started queue with an offer whose claim window passed
    When the host stops the queue
    Then the stop message names no past time
    And the message says that the claim window passed

  # D-126/R9-3: a paused stop keeps a claim window that already passed past.
  Scenario: A paused stop after the claim window does not name a time
    Given a paused queue with an offer whose claim window passed
    When the host stops the queue
    Then the stop message names no past time
    And the message says that the claim window passed

  Scenario: An expired offer after a stop stays out
    Given a stopped queue with an open offer
    When the claim window of the offer ends
    Then the host hears that the track stays out
    And the bot does not say that the track goes back to the queue

  Scenario: An auto-skip after a stop stays out
    Given a stopped queue with a claimed turn and auto-skip on
    When the auto-skip grace ends
    Then the person hears that the track stays out
    And the bot does not say that the track goes to someone else

  Scenario: A skip after a stop stays out
    Given a stopped queue with an open offer
    When the person presses Skip
    Then the person hears that the queue is stopped
    And the bot says that the track stays out
    And the bot says that no more offers come

  # R5 participant S4: the queue has no plan.
  Scenario: The queue status names no plan
    Given a queue participant with no offer and no claimed track
    When the participant uses the status command
    Then the bot says that the next offer arrives when the queue has a track
    And the status does not name a plan

  Scenario: The global queue prefers social diversity
    Given an idle participant and two eligible tracks
    And one track has an owner the participant has worked with before
    And one track has an owner the participant has never worked with
    When the scheduler assigns the next track
    Then the scheduler prefers the unfamiliar track
    And the scheduler does not use participant group labels

  # D-125: a paused queue is not finished.
  Scenario: A paused queue is not done
    Given a started queue with no open turn
    And every participant paused their offers
    When the host asks whether the queue is done
    Then the queue reads as running
    And the title round does not start

  # D-126/R9-3: a paused queue with every turn resolved can publish.
  Scenario: A paused settled queue is done
    Given a paused queue whose turns are all submitted
    When the host asks whether the queue is done
    Then the queue reads as done
    And the host can publish the reveal

  # R12: a paused finished queue opens its title round at once.
  Scenario: A paused finished queue asks its final editors for a title
    Given a paused queue whose turns are all submitted
    When the host pauses the finished queue
    Then the final editors are asked to name their tracks
    And the host can publish at once

  # R13: a reveal cancels queued title asks.
  Scenario: A reveal cancels queued title asks
    Given a paused finished queue with title asks queued
    When the host publishes the reveal before the bot sends them
    Then the bot sends no title ask
    And no title button remains

  Scenario: A queued title ask is dropped after the reveal
    Given a revealed event with a queued title ask
    When the worker drains the outbox
    Then the bot sends no title ask

  # D-126/R9-3: a seed-only signup was never a started queue.
  Scenario: A seed-only signup cannot be stopped
    Given a paused signup with seeds and no started queue
    When the host stops the queue
    Then the app refuses the stop
    And the app does not publish the reveal

  # D-125: the stop reports what it stops and starts the title round.
  Scenario: The host stops the queue and reports what it stops
    Given a started queue with an open turn
    When the host stops the queue
    Then the app sends no further offer
    And the stop reports the open turns and the tracks that are still out
    And each person with an open turn gets one stop message
    And each track's final editor is asked to name it with a short deadline
    And the status post says that the queue is stopped

  # D-125: a queue that finishes asks its final editors without a host stop.
  Scenario: A finished queue asks its final editors for a title
    Given a started queue where every track has a final edit
    And no offer can go out
    When the deadline tick runs
    Then the app asks each final editor to name their track
    And the status post says that the queue is finished
    And a second tick sends no second ask

  # D-125: the final editor can correct a title until the reveal.
  Scenario: The final editor names a queue track and can correct it until the reveal
    Given a stopped queue with a final edit on a track
    When the final editor names the track
    Then the app stores the title
    And the app audits the change when the final editor names it again
    And another participant cannot name the track

  # D-125: the status screen tells the truth about a stopped or finished queue.
  Scenario: A queue status reports a stopped or finished queue
    Given a queue participant with no offer and no claimed track
    When the queue is stopped
    Then the status says that the host stopped the queue
    And the status says that no more offers come
    When the queue is finished
    Then the status says that the queue is finished

  # D-125: the open schedule works in a queue without a plan.
  Scenario: A queue with the open schedule shows who edited what so far
    Given a started queue with the open schedule
    And one participant submitted an edit
    When a participant uses the status command
    Then the bot lists each track with the people who edited it so far
    And the list names no track code and no seed owner

  # D-125: a normal queue join names the cap, not a placeholder.
  Scenario: A queue join names the real claim cap
    Given a queue event with a claim cap of 2
    When a person joins
    Then the join message says that the person can edit up to 2 tracks
    And the join message names the host as the one who sets the number
    Given an idle participant and two eligible tracks
    And one track has an owner the participant has worked with before
    And one track has an owner the participant has never worked with
    When the scheduler assigns the next track
    Then the scheduler prefers the unfamiliar track
    And the scheduler does not use participant group labels

  Scenario: A daily window runs two dispatch waves
    Given a daily release window at 18:00 in the host IANA zone
    When the first wave runs
    Then the bot sends the ready offers
    When the second wave runs two hours later
    Then the bot sends offers for tracks that became ready after the first wave

  Scenario: The release time keeps its wall-clock time across a DST change
    Given a daily release window at 18:00 in the host IANA zone
    When the host zone changes from summer time to standard time
    Then the first wave still runs at 18:00 in the host IANA zone

  Scenario: The release uses the stored host zone
    Given an event with the host IANA zone Europe/Stockholm
    When the host sets the release time to 18:00
    Then the first wave runs at 17:00 UTC in winter
    And the first wave runs at 16:00 UTC in summer

  Scenario: A release time in the spring-forward gap moves forward
    Given an event with the host IANA zone Europe/Stockholm
    And a release time of 02:30 on the spring-forward day
    When the app computes the first wave
    Then the wave runs at 03:30 in the host IANA zone
    And the wave runs at 01:30 UTC

  Scenario: A release time in the fall-back overlap uses the earlier offset
    Given an event with the host IANA zone Europe/Stockholm
    And a release time of 02:30 on the fall-back day
    When the app computes the first wave
    Then the wave uses the earlier offset
    And the wave runs at 00:30 UTC

  Scenario: An old event uses UTC for the release
    Given an event that has no stored host zone
    When the app computes the release anchor
    Then the anchor uses UTC

  Scenario: A changed host zone moves the next release
    Given an event with the host IANA zone Europe/Stockholm
    When the host creates a new event with the zone America/New_York
    Then the next release uses the new zone

  Scenario: The last-resort rule uses the pair only when nobody else can take it
    Given a queue event
    And an expired pair
    When another ready person can take the track
    Then the app does not offer the pair
    When no other person can take the track
    Then the app can offer the pair

  Scenario: An expired offer lowers the fill-in rank and tells the host
    Given a queue event
    When an offer expires
    Then the app counts the expiry for the participant
    And the participant stays ready
    And the app starts no cooldown
    And the app opens no host decision
    And the bot tells the host about the expiry
    And the participant moves down the fill-in list

  Scenario: Each expired offer sends its own notice
    Given a participant with two offers
    When each offer expires
    Then the bot sends one expiry notice for each offer

  Scenario: A resume keeps the expiry count
    Given a participant with one expired offer
    When the participant pauses and resumes
    Then the participant keeps the expiry count

  Scenario: A claim cancels the claim reminder
    Given an offer with a claim reminder
    When the participant claims
    Then the bot sends no claim reminder for that offer
    And the other offers keep their reminder

  Scenario: A disabled claim reminder sends nothing
    Given an event with no claim reminder
    When the claim window nearly ends
    Then the bot sends no claim reminder

  Scenario: The claim reminder presets are 6, 12, none, and custom
    Given a queue event
    When the host chooses the 6-hour, 12-hour, none, or a custom reminder
    Then the app accepts each valid choice

  Scenario: The claim reminder must be before the claim window
    Given a claim window of 6 hours
    When the host sets a 6-hour claim reminder
    Then the app refuses the setting
    When the host sets a 5-hour claim reminder
    Then the app accepts the setting

  Scenario: A classic event ignores the queue claim reminder
    Given a classic event with a 6-hour claim window
    When the host creates the event with a stale 6-hour claim reminder
    Then the app creates the event
    And the event has no claim reminder

  Scenario: An old event keeps its expiry protection
    Given a queue event with expired offers from before the upgrade
    When the app opens the event
    Then the app keeps the expiry count
    And the app pauses a participant with two expiries

  Scenario: An old classic event records no expiry state
    Given a classic event with expired offers from before the upgrade
    When the app opens the event
    Then the app records the expired pairs
    And the app does not pause a participant with two expiries

  Scenario: Exposure completeness is reported, not forced
    Given a queue event with a 6-round cap and 20 participants
    When the event ends
    Then the app reports the exposed pairs and the unexposed pairs
    And the app lists each unexposed pair with a reason
    And the app does not re-offer a track forever to an unresponsive participant

  Scenario: With auto-skip on, a queue deadline miss returns the track after the grace
    Given a queue event with an auto-skip grace of 2 hours
    And a participant who claimed a track
    When the participant misses the edit deadline
    Then the turn stays overdue for 2 hours
    When the grace period ends
    Then the app records the pair as seen
    And the track returns to the pool
    And the bot tells the host and the participant
    And the app reports the missed edit in the gap report

  Scenario: With auto-skip off, a queue deadline miss waits for the host
    Given a queue event with no auto-skip grace
    And a participant who claimed a track
    When the edit deadline passed many days ago
    Then the turn stays overdue
    And the track stays with the participant
    And the host decides the turn
    And the participant can send a late file before the host decides

  Scenario: The queue stops offers at the claim cap
    Given a queue event with a claim cap of 1
    And a participant who claimed one track and then skipped it
    When the release wave runs
    Then the queue sends no offer to the participant
    And the queue reports the claim cap as the reason
    And the bot tells the participant that they have no claims left in this event

  Scenario: A pause during a release wave stops the offer
    Given a queue event with three ready participants
    When the host pauses one participant while a release wave runs
    Then the queue sends no offer to the paused participant

  Scenario: A failed release wave sends nothing and runs again
    Given a queue event with a release wave that is due
    When the release wave fails
    Then the queue sends no offer for that wave
    And the host log shows the failed wave
    And the app runs the wave again at the next check

  Scenario: The queue counts exposed, offered, and possible pairs
    Given a queue event with 8 exposed pairs, 2 offered pairs, and 90 possible pairs
    When the host opens mission control
    Then the queue facts name the three counts

  Scenario: The event facts name both wave times
    Given a queue event with two release waves
    When the host reads the event facts
    Then the app names the first wave time and the second wave time
    And the two times are two hours apart

  # R3 S5: the status names a turn by the claim count, as the card does.
  Scenario: The queue status names each turn once
    Given a queue participant who passed on an offer and then claimed two tracks
    When the participant uses the status command
    Then the status names turn 1 and turn 2 one time each
    And the status lists the pass with no turn number
