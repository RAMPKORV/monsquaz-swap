@v1 @host-ui
Feature: Host interface
  The host sees the state of the event and the next decision.
  The demo build shows the host data transfer objects from the engine.

  Scenario: A new install starts at login by default
    Given a new install with no saved settings
    Then the app starts at login
    And the host can turn that off in Settings
    And an older settings file also starts at login

  Scenario: Show warnings keeps the shell in place
    Given the schedule planner has warnings
    When the host chooses Show warnings
    Then the content pane scrolls to the warnings
    And the sidebar and top bar stay in place

  Scenario: The reveal link opens nothing before the event is active
    Given an event that has not started
    When the host opens the reveal link
    Then the publish dialog does not open

  Scenario: The host sees one next call
    Given an active classic event with an open decision
    When the host opens mission control
    Then the app shows one expanded next call
    And the app shows one primary action
    And the app lists the other decisions as numbered rows
    And the app does not show a separate decisions waiting list

  Scenario: The host sees the round numbering
    Given an active classic event in round 3
    When the host opens mission control
    Then the round grid shows R01 as the round that makes the first tracks
    And the round grid shows R02 and R03 as the rounds that pass the tracks on
    And the next call names the current round as Round 3
    And each round shows submitted, working, offered, and gap counts as text
    And the app collapses the planned rounds into one row

  Scenario: The decision queue is empty
    Given an active round with no host decision
    When the host opens mission control
    Then the app shows the calm next call line with the round close time
    And the app shows at most one primary action

  Scenario: An old expiry card only closes
    Given an event with an expiry card from before D-117
    When the host opens mission control
    Then the card shows one Dismiss action
    And the card says that an expired offer only lowers the fill-in priority of the person
    And the card shows no pause, cooldown, or offer-again choice

  Scenario: The host dismisses all expired offers at once
    Given an event with two or more old expiry cards
    When the host selects Dismiss all expired offers
    Then the app records one Dismiss for each listed expiry card
    And each track stays in the queue

  Scenario: The host types a date and time in the event time zone
    Given an event with the time zone Europe/Stockholm
    When the host types a date and time in a date field
    Then the app shows the time zone next to the field
    And the app reads the date and time in that time zone
    And the app refuses a time that a clock change skips

  Scenario: The bot row agrees with the gateway
    Given this computer runs the bot
    And the gateway is online
    When the host opens Settings
    Then the Bot runs on row says that this computer runs the bot
    And the app shows only one Reconnect bot action

  Scenario: The bot status control shows only the bot state
    Given an active classic event with an open round
    When the host opens mission control
    Then the bot status control shows the bot state
    And the bot status control does not show the round

  Scenario: The join phase closes joining from its primary action
    Given a join phase with open seed intake and missing seeds
    When the host opens mission control
    Then "Close Round 1" is the primary action
    And "Copy join instructions" is a secondary action
    And the app asks the host to confirm before it closes Round 1

  Scenario: The reveal opens stream-safe
    Given a reveal package that is not published
    When the host opens the reveal show
    Then stream-safe mode is on
    And the app hides participant names
    And the app shows a role label in place of each name
    And the app keeps the host tools

  Scenario: The demo fixtures come from the engine
    Given the fixed engine fixture seed and clock
    When the fixture generator runs
    Then it writes one host payload for each event phase
    And the same run writes the same bytes
    And the check command fails when a committed fixture is stale

  Scenario: Mission control names the next round as the host task
    Given an active classic event with every turn of the current round resolved
    And a later round is planned
    When the host opens mission control
    Then mission control says that the next round is ready
    And the primary action opens the next round

  Scenario: Mission control leads to the reveal after the last round
    Given an active classic event with every planned round complete
    And the reveal channel is mapped
    When the host opens mission control
    Then the primary action is the reveal

  Scenario: Mission control leads to the channel settings before the reveal
    Given an active classic event with every planned round complete
    And no reveal channel is mapped
    When the host opens mission control
    Then the primary action opens the channel settings

  Scenario: The app waits on the first start until the event data is ready
    Given the event data is not ready for the first seconds
    When the app starts
    Then the app shows "Loading"
    And the app does not show an error
    And the app tries again for at most 8 seconds
    When the event data becomes ready
    Then the app shows the event

  Scenario: The app tells the host what to do when it cannot start
    Given the event data does not become ready during the full wait
    When the app stops the wait
    Then the app shows "Couldn't start"
    And the app tells the host the next step
    And the app shows the error code with a copy action
    And the app shows a "Report the problem" button
    And the app shows a Retry button that starts the wait again
    And the app does not show the words "local service"

  Scenario: Report the problem sends only the error code and the app version
    Given any error
    When the host selects Report the problem
    Then the new issue contains only the error code, the app version, and a question
    And the new issue contains no path, name, token, or event data
    And the app tells the host that the issue is public

  Scenario: The host sees why Continue is not available without an event name
    Given an event setup with no event name
    When the host opens event setup
    Then the event name field is empty and shows no sample event name
    And "Review settings" is not available
    And the app shows "Name the event to continue."
    When the host types an event name
    Then "Review settings" is available

  Scenario Outline: A new install uses the time zone of the computer
    Given the computer gives the time zone "<computer>"
    And the app has no saved settings
    When the host opens the settings
    Then the app shows the time zone "<shown>"
    And the host can select a different time zone

    Examples:
      | computer         | shown            |
      | America/New_York | America/New_York |
      | Etc/UTC          | UTC              |
      | Not/A_Zone       | UTC              |

  Scenario Outline: The host uses a participant menu with a mouse
    Given a participant with the status <status>
    When the host opens the participant menu with a mouse
    And the host chooses <item>
    Then the app runs <item> for the participant
    And the app shows <result>
    And the app closes the menu

    Examples:
      | status | item         | result                 |
      | Ready  | Pause        | the pause message      |
      | Paused | Resume       | the resume message     |
      | Ready  | Away dates   | the away form          |
      | Ready  | Mark as left | the leave confirmation |
      | Left   | Restore      | the restore confirmation |

  Scenario Outline: The host uses a participant menu from the keyboard
    Given a participant with the status <status>
    When the host opens the participant menu from the keyboard
    And the host chooses <item>
    Then the app runs <item> for the participant
    And the app shows <result>
    And the app closes the menu

    Examples:
      | status | item         | result                 |
      | Ready  | Pause        | the pause message      |
      | Paused | Resume       | the resume message     |
      | Ready  | Away dates   | the away form          |
      | Ready  | Mark as left | the leave confirmation |
      | Left   | Restore      | the restore confirmation |

  Scenario: The join card stays open after the seed deadline until the host closes joining
    Given a seed round whose seed deadline passed
    When the host opens mission control
    Then the join card says that people can still join until the host closes joining

  Scenario: The join card closes when every seed is in
    Given a seed round where every expected seed arrived
    When the host opens mission control
    Then the join card says that every seed is in
    And the join card asks the host to close the round

  Scenario: A closed join card shows no join step
    Given a closed seed round
    When the host opens mission control
    Then the join card shows the closed state
    And the join card shows no join step
    And the join card shows no join command

  Scenario: The join card stops the retry advice while the bot is online
    Given an open seed round
    And an online gateway
    When the host opens mission control
    Then the join card shows the join command once
    And the join card shows no run-it-again advice

  Scenario: The join card keeps the retry advice while the bot is not online
    Given an open seed round
    And a gateway that reconnects
    When the host opens mission control
    Then the join card shows the run-it-again advice

  Scenario: The join card names a late seed only when one waits
    Given a closed seed round with one late seed
    When the host opens mission control
    Then the card shows that one late seed waits
    And the page line shows that one late seed waits for the host

  Scenario: The join card names no late seed when none waits
    Given a closed seed round with no late seed
    When the host opens mission control
    Then the app shows no late seed text

  Scenario: The irreversible late-seed choice is not the default
    Given a late seed that waits for the host
    When the host opens mission control
    Then the Accept seed choice is the primary action
    And the other choice is not the primary action
    And each choice shows its consequence

  Scenario: A rejected bot token asks for a new token
    Given a saved bot connection
    When Discord rejects the bot token
    Then the app says that Discord rejected the token
    And the app offers one action to paste a new token
    And the app keeps the other settings

  Scenario: The app shows one bot state on every surface
    Given a bot that is reconnecting
    When the host opens mission control, settings, and the restore card
    Then each surface names the same bot state
    And each surface names the same next step for the bot

  Scenario: The host sees the event phase as labelled steps
    Given an event in the join phase
    When the host opens any view
    Then the app shows the phases as four labelled steps
    And the app marks the current step
    And a classic event names the second step "Round 1 · joining"
    And a queue event names the third step "Queue"

  Scenario: Hide names masks every seed owner for screen sharing
    Given an active event where a person edits a seed of another person
    When the host turns on Hide names
    Then the app shows that track as "a track"
    And the app shows no seed owner name in the participant table
    And the app shows no seed owner name in mission control
    And the app shows no track code

  Scenario: One Hide names switch serves every view
    Given an active event
    When the host turns on Hide names in the top bar
    Then each view shows the names as hidden
    And the participant table has no second switch

  Scenario: The audit log names a track by its seed owner
    Given an audit entry for a turn on a seed of another person
    When the host opens the audit log
    Then the subject names the seed owner and the person on the turn
    And the subject shows no track code
    And a queue event names the step, not a round
    And the detail view shows the track code

  Scenario: Recent activity names a track by its seed owner
    Given an audit entry for a track
    When the host opens mission control
    Then Recent activity names the seed owner of the track
    And Recent activity shows no track code
    When the host turns on Hide names
    Then Recent activity shows no seed owner and no person name

  Scenario: A queue event names joining, not a seed deadline
    Given a queue event
    When the host opens mission control
    Then the header, the timeline, and the next step name joining
    And no host line names a seed deadline
    And the timeline names no joining deadline after the queue starts

  Scenario: Hide names hides every name in the audit log
    Given an audit entry that names a seed owner and a person
    When the host turns on Hide names
    Then the audit log shows "a track" and "a person"
    And the audit log shows no track code

  Scenario: The restore view numbers the tracks when names are hidden
    Given a restore check with two rebuilt tracks
    When the host turns on Hide names
    Then the restore view names the tracks "A track 1" and "A track 2"
    And the restore view shows no track code

  Scenario: The stepper names the schedule step during the schedule review
    Given an event in the schedule review
    When the host opens any view
    Then the third step says "Schedule, then rounds"

  Scenario: A passed seed deadline asks the host to close joining
    Given an open seed round whose seed deadline passed
    When the host opens mission control
    Then the page line tells the host to close Round 1
    And the page line does not say that nothing needs the host

  Scenario: The reveal preview says that rounds remain
    Given an active classic event in round 3 of 12
    When the host opens the reveal view
    Then the app says that the reveal is a preview while rounds remain
    And the app calls the newest version of a track the latest version
    And the app does not count an open turn as a decision

  Scenario: The host chooses Rounds or Queue right after the name
    Given the host creates a new event
    When the host opens event setup
    Then the mode choice shows Rounds and Queue after the event name
    And the mode choice is not inside the advanced settings

  Scenario: The open schedule says that it turns off anonymity
    Given the host edits the event settings
    When the host chooses the open schedule
    Then the setting says that participants are not anonymous to each other

  Scenario: Mission control links a domain term to its definition
    Given an event in the join phase
    When the host selects the word seed on the Round 1 card
    Then the app shows the definition of a seed in place

  Scenario: People can join a Draft before Round 1 opens
    Given a saved event that has not opened Round 1
    When the host opens mission control
    Then the join card says that people can sign up now
    And the join card says that the bot writes to them when Round 1 opens
    And the join card shows how many people signed up

  Scenario: The host invites people before Round 1 opens
    Given a saved event that has not opened Round 1
    And an online gateway
    When the host posts the join message from mission control
    Then the bot posts the join message in the announcement channel

  Scenario: The round count follows the number of people
    Given the host creates a new event
    When the host opens event setup
    Then the app shows no event size preset
    And the app says that the round count follows the number of people
    And the host can set a maximum round count

  Scenario: A starter pack is optional and has no type to choose
    Given the host creates a new event
    When the host opens the starter pack settings
    Then the app says that a starter pack is optional
    And the app asks for no pack type
    And the app asks for no pack requirement

  Scenario: The host sets a longer final round
    Given the host edits a classic event
    When the host opens the round timing
    Then the app shows the final round length next to the round window
    And the final round length starts at the round window

  Scenario: The final round follows the round window
    Given the host creates a classic event
    When the host sets a round window of 72 hours
    And the host does not change the final round length
    Then the final round length is 72 hours
    And the review shows the final round length

  Scenario: Round 1 uses the round length
    Given a classic event with a round window of 48 hours
    When the host opens Round 1
    Then the seed deadline starts 48 hours from now
    And the help says that the host can move the deadline

  Scenario: The mode choice is one radio group
    Given the host creates a new event
    When the host moves through the mode choice with the keyboard
    Then the mode choice has one tab stop
    And the arrow keys move between Rounds and Queue

  Scenario: The host chooses how more time and missed turns are handled
    Given the host creates a new event
    When the host opens the round timing
    Then the more-time setting asks the host by default
    And the host can approve the first 6 hours at once
    And the auto-skip of a missed turn is off by default
    And the auto-skip says that it is the only time the app moves a track without the host

  Scenario: The host reopens Round 1 from the schedule review
    Given a classic event in the schedule review
    When the host opens mission control
    Then the app shows "Reopen Round 1" with a future deadline
    When the host selects "Reopen Round 1"
    Then the app sends the reopen to the engine

  Scenario: Rounds mode names the close step Round 1
    Given a classic event in the join phase with two seeds
    When the host selects "Close Round 1"
    Then the confirmation is titled "Close Round 1?"
    And the confirmation says that the step also closes joining
    And the app shows no "Close joining" control

  Scenario: The disabled close step names its reason
    Given a classic event in the join phase with fewer than two seeds
    When the host opens mission control
    Then "Close Round 1" is not available
    And the control points to the two-seed minimum

  Scenario: An open round is not called closed after its deadline
    Given an active classic event whose round deadline passed
    When the host opens mission control
    Then the timeline says that the round deadline passed
    And the timeline does not say that the round closed

  Scenario: The join message holds the steps that the join card shows
    Given a saved event that has not opened Round 1
    When the host posts the join message
    Then the message has no seed step
    And the message does not name a seed deadline

  Scenario: The outage card offers no join post after joining closed
    Given an active classic event with an outage decision
    When the host opens the outage card
    Then the card shows no join window
    And the card offers no post to the announcement channel

  Scenario: Event setup uses one page to create and to edit
    Given an event that is not locked
    When the host opens event setup
    Then the app shows the same page as for a new event
    And the app shows no step list
    And the host reviews the settings and then saves them

  Scenario: Advanced stays open while the host types a maximum
    Given an event setup with Advanced open
    When the host types a two-digit maximum rounds value
    Then Advanced stays open

  Scenario: A locked event shows the setup page with read-only fields
    Given an event whose Round 1 is closed
    When the host opens event setup
    Then the locked fields are read-only
    And the round window stays editable

  Scenario: A queue event has no expected track count
    Given the host creates a queue event
    When the host opens the queue settings
    Then the app asks for no expected track count
    And the app says that the queue starts with the tracks that arrived

  Scenario: The host sees a track by its owner
    Given a track that Mira seeded
    When the host sees the track in a host view
    Then the app calls the track "Mira's track"
    And Hide names shows "a track"

  Scenario: Rounds mode host copy never says close joining
    Given a rounds event whose Round 1 is open
    When the host reads mission control, the participants, and the planner errors
    Then every close step says "Close Round 1"
    And no host text says "close joining" or "joining closes"

  Scenario: A paused Round 1 still takes seeds
    Given a rounds event that the host paused while Round 1 is open
    When the host opens mission control
    Then the join card says that joining is paused
    And the join card says that seeds still arrive and the deadline waits

  Scenario: The queue stepper has no schedule step
    Given a queue event whose joining is closed
    When the host looks at the phase stepper and the sidebar
    Then the step says "Start the queue"
    And no step names a schedule

  Scenario: Hide names never says the host can see who made what
    Given mission control with Hide names off
    When the host turns on Hide names
    Then mission control says that names are hidden for screen sharing
    And mission control does not say that the host can see who made what
    When the host opens the participants
    Then the page header says that names are hidden for screen sharing
    And the page header does not say that the host can see who made what

  Scenario: Hide names masks the schedule matrix
    Given a draft schedule
    And the host turned on Hide names
    When the host opens the schedule planner
    Then no matrix cell, graph label, or group list shows a person name
    And each cell keeps its state

  Scenario: The host can delete the event while Round 1 is open
    Given a rounds event whose Round 1 is open with fewer than two seeds
    When the host opens mission control
    Then the Round 1 card links to Delete event data in Settings

  Scenario: Delete event data asks for the event name
    Given an event in the desktop app
    When the host chooses Delete event data
    Then the dialog asks the host to type the event name
    And the delete button stays off until the name matches

  Scenario: The runbook sits beside the handover sheet
    Given an event on mission control
    When the host opens the host files
    Then the handover sheet and the runbook download are side by side
    And each one has one sentence on when to use it

  Scenario: The host sees a late file marked late
    Given a file that arrived after the turn deadline and before the round moved on
    When the host opens the participants
    Then the turn shows "late"

  Scenario: The host sees who will step in
    Given a participant who pressed Step in on a track card
    When the host opens the participants
    Then the row shows "Will step in"

  Scenario: The host compares the version before and after a turn
    Given a submitted turn
    When the host opens Compare before/after
    Then A plays the version before and B plays the version after
    And a switch between A and B keeps the playback position
    And both versions play from opaque preview URLs
    And the dialog shows the change summary

  Scenario: The phase stepper labels stay visible at 640 px and 200% zoom
    Given an event in the join phase
    When the host opens mission control at 640 px
    Then the four phase labels stay visible
    And each label stays inside the window
    And no label clips

  Scenario: Hide names masks every person the mission names
    Given an active event with seed owners, editors, and a late seed
    When the host turns on Hide names
    Then the event facts name no person
    And the pack review names no person
    And the late seed title names no person
    And the decision titles name no person

  Scenario: Queue destructive dialogs name the step
    Given a queue event where a person edits a track
    When the host opens the leave, remove, or ban dialog
    Then the dialog names the track as "Mira's track · Step 1"
    And the dialog names no round

  Scenario: The skip confirmation names the track and the step
    Given a queue event where a person holds a track
    When the host selects Skip their turn
    Then the confirmation title names the track and the step
    And the sentence names the track and the step

  Scenario: A queue join message never asks for a track count
    Given a queue event with no starter pack
    When the host reads the join instructions
    Then step 2 says that the bot takes the first track
    And step 2 says that the host sets the track count
    And step 2 does not ask the person how many tracks to edit

  Scenario: A rounds late seed joins the event
    Given a rounds event with a late seed
    When the host opens mission control
    Then the late seed card says that Accept adds the track and the person to the event
    And the late seed card does not say "to the queue"

  Scenario: The compare view puts focus on Play
    Given a submitted turn
    When the host opens Compare before/after
    Then the Play control has focus
    And Space starts playback
    And A and B switch the version

  Scenario: Leaving the reveal restores the pre-reveal Hide names value
    Given mission control with Hide names off
    When the host opens the reveal show and then leaves it
    Then Hide names is off again

  Scenario: Reopen Round 1 asks before it sets the draft schedule aside
    Given a classic event in the schedule review with a draft schedule
    When the host selects "Reopen Round 1"
    Then the app asks for confirmation
    And the confirmation says that the draft schedule is set aside
    And the app sends the reopen only after the host confirms

  Scenario: The Draft next step opens Round 1 from the card
    Given a saved event that has not opened Round 1
    When the host opens mission control
    Then the What needs you card shows the next action for Round 1
    And the action moves the host to the deadline field

  Scenario: Queue mode marks no nav step current during the schedule review
    Given a queue event whose joining is closed
    When the host opens the schedule review
    Then the Queue nav item is not current
    And the sidebar keeps Mission control as the place to start the queue

  Scenario: The Queue page offers the queue actions
    Given a queue event
    When the host opens the Queue page
    Then the page shows the queue state
    And the page offers Send now, Stop the queue, and the reveal
    When the host stops the queue
    Then the page says that the queue is stopped
    And the page offers no batch that the bot will never send

  Scenario: The People open schedule banner names the queue history
    Given a queue event with the open schedule
    When the host opens the participants
    Then the banner says that participants see who edited what so far
    And the banner does not promise a matrix or group names

  Scenario: A paused event shows no expired due time
    Given a paused event where a person holds a turn
    When the host opens the participants
    Then the due time reads as on hold until the host resumes
    And the page shows no past due time

  Scenario: The album export names the seed owner, not the track code
    Given a submitted track with no final audio
    When the host opens the album exports
    Then the keepsake blocker names the seed owner's track
    And the blocker shows no track code

  Scenario: The queue host downloads the runbook without a schedule
    Given a queue event with no schedule
    When the host opens the host files
    Then the runbook download is available
    And the app names no missing schedule

  Scenario: A queue reveal is blocked while the queue still has turns
    Given a queue event with a turn still out
    When the host opens the reveal preview
    Then Publish reveal is not available
    And the page names the tracks that are still out
    And the page says that Publish opens when the queue is done or the host stops it

  Scenario: The reveal preview before the queue starts names no Stop
    Given a queue event before its first batch
    When the host opens the reveal preview
    Then Publish reveal is not available
    And the page says that the queue has not started
    And the page says that Publish opens after the host starts the queue
    And the page offers no Stop the queue
    And the page does not say that the host can stop the queue

  Scenario: The stop dialog opens nothing before the queue starts
    Given a queue event before its first batch
    When the host opens the stop dialog link
    Then no stop dialog opens

  Scenario: A start clears a pre-start stop link on Mission control
    Given a queue event before its first batch and the stop dialog link
    When the host opens mission control
    Then no stop dialog opens
    When the queue starts
    Then no stop dialog opens without a click

  Scenario: A start clears a pre-start stop link on the reveal page
    Given a queue event before its first batch and the stop dialog link
    When the host opens the reveal preview
    Then no stop dialog opens
    When the queue starts
    Then no stop dialog opens without a click

  Scenario: A remount after the queue starts keeps the refused stop link closed
    Given a queue event before its first batch and the stop dialog link
    When the host opens mission control
    Then the app drops the stop dialog link
    When the host opens mission control again after the queue starts
    Then no stop dialog opens without a click

  Scenario: The publish dialog blocks a reveal with no tracks
    Given an event with no tracks
    When the host opens the publish dialog link
    Then Publish reveal is not available
    And the dialog says that the event has no tracks

  Scenario: A stopped queue with open turns names them before the reveal
    Given a stopped queue with a turn still open
    When the host opens the reveal preview
    Then Publish reveal is not available
    And the page says that the queue is stopped
    And the page names each open turn
    When the last open turn ends
    Then Publish reveal is available

  Scenario: The host stops a running queue
    Given a queue event with tracks still out
    When the host chooses Stop the queue on mission control
    Then the app asks for confirmation once
    And the confirmation names the tracks that are still out
    And the confirmation says that open offers and claimed turns finish
    When the host confirms
    Then the app stops the queue and starts no new batch
    And each final editor is asked to name a track
    And Mission control keeps the final editors' title deadline

  Scenario: The queue stop keeps the title deadline on Mission control
    Given a queue event the host stopped
    When the host opens mission control
    Then the page names the final editors' deadline
    And the line stays after the 30 s refresh

  Scenario: The title window ends and the host may publish
    Given a stopped queue whose title window has ended
    When the host opens mission control
    Then the page says that the title window ended
    And the page says that the host can publish
    When the host opens the reveal preview
    Then the page keeps the title-window line
    And Publish reveal is available

  Scenario: The host can stop a paused queue
    Given a paused queue event with a turn still open
    When the host chooses Stop the queue
    Then the app stops the queue without a resume first
    And the paused page says that the queue is stopped

  Scenario: The paused stop moves the title deadline with the resume
    Given a paused queue event with a turn still open
    When the host chooses Stop the queue
    Then the confirmation says that the title deadline moves with the resume
    And the confirmation names no absolute time

  Scenario: The paused stop toast names no absolute title deadline
    Given a paused queue event with a turn still open
    When the host chooses Stop the queue
    Then the toast says that the title deadline moves with the resume
    And the toast names no absolute time

  Scenario: A paused signup offers no Stop the queue
    Given a queue event that paused during joining
    When the host opens mission control
    Then the page offers no Stop the queue
    And the Queue page offers no Stop the queue
    And the reveal preview offers no Stop the queue

  Scenario: The paused title window reads the server answer
    Given a stopped queue that paused before its title deadline
    And the stored title deadline is in the past
    When the host opens the Queue page
    Then the page says that the title window waits for the resume
    And the page does not say that the title window ended

  Scenario: The title window ends while an open turn still blocks Publish
    Given a stopped queue whose title window has ended
    And an open turn remains
    When the host opens the Queue page
    Then the page says that Publish opens when the last open turn ends
    And the page does not say that the host can publish
    When the host opens the reveal preview
    Then the page says that Publish opens when the last open turn ends
    And the page does not offer a publish

  Scenario: Mark missed on a stopped queue keeps the track out
    Given a stopped queue with an open turn
    When the host chooses Mark missed
    Then the confirmation says that the track stays out
    And the confirmation does not say that the track goes back to the queue

  Scenario: The promoted queue blocker card offers Stop the queue
    Given a queue event whose reveal is blocked by tracks that are still out
    When the host opens the blocked reveal card
    Then the top banner offers Stop the queue
    And the same confirmation opens
    And Publish stays off until the host stops the queue or the queue is done

  Scenario: The reveal gate refreshes as soon as the queue stops
    Given a queue reveal with tracks that are still out
    When the host stops the queue from the reveal page
    Then the reveal package loads again at once
    And the page does not wait for the 30 s poll

  Scenario: Away dates are not offered after the lock
    Given a rounds event that has passed the schedule review
    When the host opens the participant menu
    Then the menu offers no away dates
    And the menu names the away dates as a step before the lock
    And the menu points to Pause offers for the running event

  Scenario: Away dates are not offered in Schedule review
    Given a rounds event in the schedule review
    When the host opens the participant menu
    Then the menu offers no away dates
    And the menu says that away dates close at the roster lock
    And the menu points to Pause offers for the paused event

  Scenario: The host restores a removed person
    Given a removed person who is not blocked
    When the host restores the person from their row
    Then the person is active again
    And the audit log records the restore
    And a blocked removed person must be unblocked in Settings first

  Scenario: The host unblocks a removed person and restores them
    Given a removed person who is blocked in this event
    When the host unblocks the person in Settings
    Then the Participants page offers the Restore action
    And the host restores the person without a reload

  Scenario: A removed person cannot be restored after the reveal
    Given a removed person and a published event
    When the host opens the Participants page
    Then the Restore action is disabled
    And the row says that the event is revealed

  Scenario: A left person cannot return after the reveal
    Given a person who left and a published event
    When the host opens the Participants page
    Then the Restore action is disabled
    And the row says that nobody can return
    When the host opens the restore link
    Then no dialog opens
    And no dialog promises planned turns or a next batch

  Scenario: A pre-lock restore asks for a first track
    Given a person who left before the roster lock with no first track
    When the host asks the person to return
    Then the confirmation names the first-track rule
    And the confirmation does not promise planned turns

  Scenario: A pre-lock restore in queue mode asks for a first track
    Given a queue event in joining and a person who left with no first track
    When the host asks the person to return
    Then the confirmation names the first-track rule
    And the confirmation says that the queue has not started
    And the confirmation promises no offers before the queue starts

  Scenario: A restore in a stopped queue names no new offers
    Given a stopped queue and a person who left
    When the host asks the person to return
    Then the confirmation says that the queue is stopped
    And the confirmation says that no offers come unless a new queue starts
    And the confirmation promises no next batch

  Scenario: A restore in a done queue names no next batch
    Given a done queue and a person who left
    When the host asks the person to return
    Then the confirmation says that the queue is done
    And the confirmation says that no further offers come
    And the confirmation promises no next batch

  Scenario: A restore in a stopped, done queue says the queue is done
    Given a stopped queue that has finished and a person who left
    When the host asks the person to return
    Then the confirmation says that the queue is done
    And the confirmation does not say that the queue is stopped

  Scenario: A queue schedule-review restore asks for a first track
    Given a queue event in schedule review and a person who left with no first track
    When the host asks the person to return
    Then the confirmation names the first-track rule
    And the confirmation says that the queue has not started

  Scenario: People after the reveal names no return
    Given a left person, a removed person, and a published event
    When the host opens the Participants page
    Then the status legend does not say that a left person can be asked back
    And the page does not say that a removed person can be restored

  Scenario: People after the reveal offers no leave or remove
    Given a published event
    When the host opens an active person's row menu
    Then the menu offers no "Mark as left" action
    And the menu offers no "Remove from the event" action

  Scenario: People after the reveal offers no link, unlink, or add file
    Given a published event
    When the host opens an active person's row menu
    Then the menu offers no "Link another account" action
    And the menu offers no "Add their file" action
    When the host opens a linked person's row menu
    Then the menu offers no "Unlink" action

  Scenario: The revealed block dialog blocks future joins only
    Given a published event
    When the host chooses Block on a person's row
    Then the dialog says that the block stops future joins
    And the dialog offers no public credit choice
    And the dialog says that no credits change
    And the dialog says that no one leaves the event

  Scenario: The Settings block dialog blocks future joins only after the reveal
    Given a published event
    When the host chooses Block someone in Settings
    Then the dialog says that the block stops future joins
    And the dialog offers no public credit choice
    And the dialog says that no credits change
    And the dialog names no open turn

  Scenario: A link dialog after the reveal opens no dialog
    Given a published event
    When the host opens the link dialog link for a person
    Then no dialog opens

  Scenario: A publish closes the leave and remove actions on Participants
    Given an event that is ready to reveal
    When the host publishes the reveal
    And the host opens the Participants page
    Then the page names no leave action
    And the page names no remove action

  Scenario: A leave link after the reveal opens no dialog
    Given a published event
    When the host opens the leave link for a person
    Then no dialog opens

  Scenario: A remove link after the reveal opens no dialog
    Given a published event
    When the host opens the remove link for a person
    Then no dialog opens

  Scenario: A pending restore after the reveal names no expiry
    Given a left person with a pending restore and a published event
    When the host opens the Participants page
    Then the row says that the restore ask is closed
    And the row names no expiry

  Scenario: Hide names masks the Publish dialog blockers
    Given a queue event whose publish is blocked by tracks that are still out
    And the host turned on Hide names
    When the host opens the Publish dialog
    Then each blocker names a track and no seed owner
    And each blocker shows no person name

  Scenario: The restore preview names no person while names are hidden
    Given a restore preview that lists people who changed the event
    And the host turned on Hide names
    When the host opens the restore preview
    Then each lost change names a track and a person
    And the person reads as "a person"
    And no restore line shows a real name

  Scenario: Recent activity never repeats the actor
    Given an audit entry whose action starts with the actor
    When the host opens mission control
    Then Recent activity prints the actor once
    And Recent activity shows no repeated actor word

  Scenario: Hide names keeps each pack review row distinct
    Given a pack review with two seeds
    And the host turned on Hide names
    When the host opens mission control
    Then the pack review row shows the count of people
    And each review row reads "the first person" or "the second person"

  Scenario: The pack review ask is disabled after the start and names a real control
    Given an event whose first step is closed and whose schedule or queue has started
    When the host opens mission control
    Then the app disables Ask for a new file
    And the app says that the host can keep the seed or remove the person
    And the app names no reopen control that the screen does not have

  Scenario: Queue setup names the claim and edit windows, not Round 1
    Given a queue event in setup
    When the host opens the review
    Then the lock row names the claim and edit windows
    And the lock row says that both lock when the host starts the queue
    And the lock row does not name a round length

  Scenario: Queue setup adds the pack before opening joining
    Given a queue event in setup
    When the host opens the starter pack help
    Then the app says to add the pack before the host opens joining
    And the app says that the bot posts the pack in the announcement channel

  Scenario: A queue open schedule shows who edited what so far
    Given a queue event in setup
    When the host chooses the open schedule
    Then the setting says that people see a live list of who edited what so far

  Scenario: The reopen field holds the future deadline
    Given a classic event in the schedule review
    When the host opens the Round 1 card
    Then the deadline field is labelled "New Round 1 deadline"
    And the help says that the field is used only if the host reopens Round 1

  Scenario: First run makes the starter pack optional
    Given a new install with no event
    When the host opens mission control
    Then the setup step names the event name and the event shape
    And the setup step says that the host can add a starter pack later

  Scenario: A blocked row never offers a file replacement
    Given a removed person who holds a submitted file
    When the host opens the participant table
    Then the row says that the last file stays until the track moves
    And the row offers no file replacement
    And the row points to Unblock in Settings

  Scenario: Blocking starts in this event and offers every event
    Given a host who blocks a person in advance
    When the host opens the block dialog
    Then the scope starts on this event
    And the dialog offers the every-event scope
