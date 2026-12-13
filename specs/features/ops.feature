@v1 @ops
Feature: Host operations and recovery
  A non-technical host can run an event.
  The bot and the local data survive normal failures.

  Scenario: The app checks a pasted token without a button
    Given the setup dialog without a bot connection
    When the host pastes a bot token
    Then the app checks the token
    And the app shows the bot identity

  Scenario: The app names a pasted client secret
    Given the setup dialog without a bot connection
    When the host checks the client secret of the application
    Then the app shows that Discord rejected the key
    And the app tells the host to copy the key from the Bot tab

  Scenario: The invite uses the application id and the needed permissions
    Given a valid bot token
    When the app makes the invite link
    Then the invite names the application id of the bot
    And the invite asks for the bot scope and the command scope
    And the invite asks for the permissions to post, attach files, and use private threads

  Scenario: The app finds the server after the invite
    Given a valid bot token and a bot in no server
    When the host adds the bot to one server
    Then the app finds the server without a refresh action
    And the app selects that server

  Scenario: The host changes the server and channels with the stored token
    Given a saved bot connection
    When the host chooses "Change server or channels"
    Then the app loads the servers with the stored token
    And the app does not ask for the bot token
    When the host selects the server, an announcement channel, and a reveal channel
    And the host saves the connection
    Then the app keeps the stored token
    And the app stores the new channel ids

  Scenario: No bot token is stored on this computer
    Given a new installation
    When the host opens "Connect the Discord bot"
    Then the app says that no bot token is stored on this computer
    And the app shows the bot token field

  Scenario: The host replaces the stored bot token
    Given a saved bot connection
    When the host pastes a new bot token
    And the host saves the connection
    Then the app replaces the stored token in the operating system keychain

  Scenario: A failed channel request does not ask for the stored token
    Given a saved bot connection
    When a channel request fails
    Then the app reports what happened and what to do
    And the app does not ask the host for the bot token

  Scenario: The bot token is never shown again
    Given a saved bot token
    When the host opens Settings
    Then the app shows only that a token is configured
    And the app does not show the token
    And the app does not show the last characters of the token

  Scenario: The host maps the announcement and reveal channels
    Given a valid bot token and a guild
    When the host selects the announcement channel and the reveal channel
    Then the app stores both channel ids
    And the app warns when the reveal uses the announcement channel
    And the app allows the host to keep the choice
    And the app refuses a channel that the bot cannot see

  Scenario: A bot that lost access names the repair
    Given a saved bot connection
    When Discord reports that the bot lacks access
    Then the setup names the channel permission
    And the setup offers a Repair access action

  Scenario: The host sends the test message to a server member
    Given a saved bot connection
    When the host selects a member of the server as the test recipient
    And the host sends the test message
    Then the bot sends a test direct message to that member
    And the app does not show a field for a Discord ID

  Scenario: The app cannot find the owner of the bot application
    Given a bot application without a known owner
    When the host saves the bot connection
    Then the app saves the connection
    And the app tells the host to send the test message to someone else

  Scenario: Clearing the bot connection forgets the owner
    Given a saved bot connection with a known owner
    When the host clears the bot connection
    Then the app forgets the owner of the bot application

  Scenario: The bot registers the guild command
    Given a valid bot token and a guild
    When the bot connects to Discord
    Then the app registers the swap command in that guild
    And the command contains the participant subcommands
    And no subcommand has an option
    And the app reports the bot as online after Discord sends ready

  Scenario: The bot registers no host command
    When the bot registers the guild command
    Then the command has no host-lock subcommand
    And the command has no host-reveal subcommand
    And the command has no host-status subcommand

  Scenario: The help text names only the current commands
    When the participant uses the help command
    Then the help text tells the participant to send the file in the DM
    And the help text names no command

  Scenario: Closing the window keeps the bot online
    Given an app with an online bot
    When the host closes the window
    Then the app stays in the tray
    And the bot stays online
    When the host chooses Quit
    Then the app stops the bot
    And the app closes the database

  Scenario: A second instance is refused
    Given a running app instance
    When the host starts a second instance
    Then the second instance exits
    And the first instance stays in control
    And no second bot session starts

  Scenario: A crash after a send does not duplicate the message
    Given a message that the app sent to Discord
    And the app stopped before it recorded the send
    When the app restarts a short time later
    Then the app sends the message again
    And the recipient gets the message one time
    And the app records the send

  Scenario: A crash before a send does not lose the effect
    Given an assignment that was committed but not sent
    When the app crashes and restarts
    Then the app retries the send once
    And the recipient receives the message
    And the delivery row records the recovery

  Scenario: The host restarts during an active event
    Given an active event with committed assignments
    When the host closes the app and starts it again
    Then the event state and the seen ledger are unchanged
    And the outbox contains every unacknowledged effect
    And the app retries each unacknowledged effect
    And the app never loses a committed effect

  Scenario: A failed command does not change state
    Given a command that changes an assignment and enqueues an effect
    When the command fails before it commits
    Then the assignment keeps its previous state
    And the outbox contains no effect for the failed command

  Scenario: The audit log shows the offer reason
    Given a queue offer with a re-offer reason
    When the host opens the audit log
    Then the app shows the reason
    And the CSV export contains the reason

  Scenario: An audit row opens with the full reason and the change
    Given an audit row for a deadline move
    When the host opens the row
    Then the app shows the full reason as text
    And the app shows each changed value before and after
    And the app shows the actor, the subject, and the time

  Scenario: An audit entry without a reason shows no Reason label
    Given an audit entry without a reason
    When the host reads the audit log
    Then the entry shows no Reason label
    And the entry still shows its action and its time

  Scenario: The app makes a backup before an event state transition
    Given a backup folder that the host chose
    And an event in the signup state
    When the host locks the roster
    Then the app writes a backup record of the signup state before the event changes state
    And the backup record contains the event data
    And the backup record contains every stored track file

  Scenario: A failed backup stops the transition
    Given a backup folder that the app cannot write to
    And an event in the signup state
    When the host locks the roster
    Then the app refuses the transition
    And the event stays in the signup state
    And the app shows the last backup failure
    And the app does not change the event state

  Scenario: The app makes a daily backup
    Given a backup folder that the host chose
    And no daily backup from the last 24 hours
    When the daily backup timer runs
    Then the app writes a daily backup
    And the app writes daily backups only while the app runs

  Scenario: The host makes a backup on request
    Given a backup folder that the host chose
    When the host chooses Back up now
    Then the app writes a manual backup

  Scenario: The app shows the last backup failure
    Given a failed automatic backup
    When the host opens the backup status
    Then the app shows Attention
    And the app shows the failure time and the error code
    And the app does not show On
    And the app says that the event state did not change

  Scenario: The restore wizard starts without a backup folder
    Given an installation with no backup folder
    When the host opens the restore wizard
    Then the app asks the host to choose a folder
    And the footer offers Choose folder

  Scenario: The host chooses a backup folder
    Given an installation with no backup folder
    When the host chooses a folder outside the app data folder
    Then the app stores the folder
    And the app shows the folder name
    And the app refuses a folder inside the app data folder
    And the app refuses a cloud-synced folder

  Scenario: The app shows the backup history
    Given a backup folder with three complete backups
    When the host views the backup status
    Then the app shows each backup time in the event timezone
    And the app shows the backup kind and the event state

  Scenario: A backup copies each file one time
    Given a backup folder that contains a file from an earlier backup
    When the app writes a new backup
    Then the app does not copy that file again
    And the new backup record refers to that file

  Scenario: A partial backup never looks complete
    Given a backup that stops before the app writes the backup record
    When the host opens the restore wizard
    Then the app does not show the partial backup
    And the next backup removes the partial backup

  Scenario: Retention removes old backups
    Given 21 state-change and manual backups and 15 daily backups
    When the app writes a new backup
    Then the app keeps the newest 20 state-change and manual backups
    And the app keeps the newest 14 daily backups
    And the app removes each file that no kept backup refers to

  Scenario: Retention keeps the newest complete backup
    Given a backup folder where the newest backup is the only complete backup
    When retention runs
    Then the app keeps the newest complete backup

  Scenario: The restore wizard checks the backup
    Given a backup folder
    When the host chooses a backup to restore
    Then the app checks the backup record
    And the app runs the integrity check
    And the app checks that every file exists and matches its hash
    And the app shows the events, the event states, and the backup time
    And the app shows the time in the event timezone

  Scenario: The restore wizard refuses a damaged backup
    Given a backup with a damaged file
    When the host chooses the backup
    Then the app refuses the restore
    And the app does not change the event data
    And the app shows an error code
    And the app tells the host to choose another backup

  Scenario: The restore wizard warns about an old backup
    Given event data with audit entries after the backup time
    When the host chooses the backup
    Then the app warns that the backup is older than the event data
    And the app states that the restore removes the claims and the submissions after the backup
    And the app states that the bot reads its own DMs and finds each track that it sent after the backup

  # D-090: a restore during an event must not give a participant a track
  # again. The bot reads its own DMs and fallback threads first.

  Scenario: A restore during an event reads the bot DMs before the bot sends
    Given an active event with a backup
    And two participants claim tracks after the backup
    And the bot only offered a track to a third participant
    When the host restores the backup
    Then the bot sends nothing until the restore check ends
    And the app marks each track that the bot sent after a claim as seen for that participant
    And the app claims each open offer that the DMs show as claimed
    And the app does not mark the track that the bot only offered as seen

  Scenario: A restore check that cannot read Discord keeps sending paused
    Given a restore check that cannot read the DMs of a participant
    Then the bot sends nothing
    And the app shows why the check stopped
    And the app shows the action "Check the bot connection, or send to the others"
    When the bot can read the DMs again
    Then the restore check ends
    And the app marks the track in the DMs as seen

  Scenario: The host sends to the others during a restore check
    Given a restore check that cannot read the DMs of one participant
    When the host chooses "Send to the others"
    Then the app records the choice in the audit log
    And the bot sends again to every other participant
    And the bot sends no offer and no file to that participant
    And that participant stays paused until a read succeeds or the host removes the participant

  Scenario: A restore check that reads only part of a DM keeps sending paused
    Given a restore check that cannot read a DM back to the backup time
    When the restore check runs
    Then the restore check does not end
    And the bot sends nothing
    And the app tells the host that the bot could not read the DMs back to the backup time

  Scenario: A restore check with a different bot account does not end
    Given a backup that belongs to another bot account
    When the restore check runs
    Then the restore stays blocked
    And the card names the account mismatch
    And the card states that a backup never holds the bot token
    And the card offers "Paste a new key" beside "Reconnect bot"

  Scenario: A restore check finds a claim in a fallback thread
    Given a participant with closed DMs who claims a track after the backup
    And the participant left the fallback thread
    When the restore check runs
    Then the app finds the thread by its stored id
    And the app marks the track as seen for that participant

  Scenario: A restore check finishes when a stored fallback thread is gone
    Given a restore check with a stored fallback thread that Discord no longer has
    When the restore check runs
    Then the restore check ends

  Scenario: A late join after a restore reads the fallback thread
    Given a restore check that knows a fallback thread for a person who joined after the backup
    When the person joins after the restore
    Then the app reads the stored thread
    And the app stores the thread for the live path
    And the app marks the track as seen for that person

  # D-127/R9-2: a stored thread is usable before the first send.
  Scenario: A stored fallback thread adds the member before its first use
    Given a person with a stored fallback thread
    When the bot sends a message in it
    Then the bot adds the person as a member
    And an archived thread is replaced by a fresh stored thread

  Scenario: A restore check finds a turn in a round that the backup does not have
    Given a backup from before a round opens
    And a participant claims a track in that round after the backup
    When the restore check ends
    Then the app marks the track as seen for that participant
    And the summary says that the turn needs a host decision
    When the host opens the round again
    Then the participant does not get that track again

  Scenario: A restore check does not send a queued file a second time
    Given a track file that waits in the outbox when the host makes a backup
    And the bot sends the file after the backup
    When the restore check ends
    Then the app cancels the queued file

  Scenario: A claim and a skip after the backup stay seen
    Given a participant who claims a track and then skips it after the backup
    When the restore check ends
    Then the app marks the track as seen for that participant
    And the app records the turn as skipped after the claim

  Scenario: A leave after the backup stays a leave
    Given a participant who leaves the event after the backup
    When the restore check ends
    Then the app records the participant as left
    And the track that the participant claimed stays seen

  Scenario: A return after a leave stays a return after a restore
    Given a participant who leaves after the backup
    And the participant returns after the leave
    When the host restores the backup
    And the restore check ends
    Then the participant is active
    And the bot sends the return as a DM

  Scenario: A join after a restore reads the DMs first
    Given a restored event that a person did not join in the backup
    When the person joins the event
    Then the bot reads the DMs of the person before it accepts the join
    And the app marks each track in the DMs as seen for that person
    And the bot refuses the join for now when it cannot read the DMs

  Scenario: A press during the restore check gets one answer
    Given a restore check that waits
    When a participant presses a button or uses a command
    Then the bot answers "The bot is checking its messages. Try again in a few minutes."
    And the app does not run the action later

  Scenario: The restore check reads every track message form
    Given each claim, submission, skip, and leave message that the app has sent
    When the restore check reads the message
    Then the app finds the track code or the leave

  Scenario: A restore of an event before the roster lock runs the restore check
    Given a backup from before the roster lock
    And the bot sends offers and track files after the backup
    When the host restores the backup
    Then the restore check reads the DMs of every person in the restored roster
    And the app marks each track that the bot sent after a claim as seen
    And no participant gets a track again
    And the bot does not wait when the DMs show nothing after the backup

  Scenario: The restore check waits for the bot token after a restore
    Given a completed restore
    And no bot token in the operating system keychain
    When the bot would send
    Then the bot sends nothing
    And the app offers one action to add the bot token

  Scenario: The restore wizard refuses a backup from a newer app
    Given a backup record from a newer app version
    When the host chooses the backup
    Then the app refuses the restore
    And the app tells the host to update the app
    And the app does not change the event data

  Scenario: A failed restore offers its fix
    Given a restore that stops before it installs the backup
    When the restore check ends
    Then the app does not change the event data
    And the app names the cause and offers its action

  Scenario: The host must type a confirmation to restore
    Given a checked backup
    When the host types a word other than RESTORE
    Then the app refuses the restore
    And the app does not change the event data
    And the app shows a confirmation error

  Scenario: A restore keeps the replaced event data
    Given current event data and a checked backup
    When the host confirms the restore
    Then the app moves the current event data to a recovery folder
    And the app installs the backup record and its files
    And the app records the restore in the audit log
    And the app offers Open recovery folder

  Scenario: A restore keeps the bot token
    Given a completed restore
    When the restore wizard finishes
    Then the bot token stays in the operating system keychain
    And the app offers Reconnect bot
    And the app offers Add bot token when no token exists

  Scenario: A backup never contains the bot token
    Given a bot token in the keychain
    When the app writes a backup
    Then no file in the backup folder contains the bot token

  Scenario: A second computer refuses to start the bot
    Given a bot lock from another computer with a check time less than 5 minutes old
    When the app tries to start the bot
    Then the app refuses to start the bot
    And the app tells the host that another computer holds the bot lock
    And the app says that the bot lock clears 5 minutes after the last check

  Scenario: A stale bot lock does not block the bot
    Given a bot lock from another computer in the backup folder or in Discord
    And the bot lock has a check time 5 minutes old or older
    When the app tries to start the bot
    Then the app starts the bot
    And the app records this computer in the bot lock

  Scenario: The host takes over the bot lock
    Given a bot lock from another computer with a recent check time
    When the host types TAKE OVER
    Then the app records this computer in the bot lock
    And the app records the takeover for every event in the data folder
    And the app records the takeover in the audit log
    And the app writes the takeover to the bot lock message in Discord
    And the app can start the bot after the host chooses Reconnect bot

  Scenario: A computer that lost the bot lock stops the bot
    Given a running bot on this computer
    And a newer bot lock from another computer in the backup folder
    When the bot lock timer runs
    Then the app stops the bot
    And the app tells the host that another computer took over
    And the app clears the lost-lock message when this computer holds the bot lock again

  Scenario: A recent bot lock in Discord blocks the bot without a shared backup folder
    Given no shared backup folder
    And a bot lock message from another computer with a check time less than 5 minutes old
    When the app tries to start the bot
    Then the app refuses to start the bot
    And the bot sends no message to participants
    And the app tells the host that another computer holds the bot lock

  Scenario: A takeover stops the old computer before its next send
    Given a shared backup folder and another computer took over
    When the bot tries to send a message
    Then the app does not send the message
    And the app keeps the message for a later send

  Scenario: A takeover in Discord stops the old computer at its next bot lock check
    Given no shared backup folder
    And a running bot on this computer
    And another computer takes over the bot lock in Discord
    When the next bot lock check runs
    Then the app stops the bot
    And the app tells the host that another computer took over
    But the old computer can send messages until that check

  Scenario: The bot lock message names no person and no computer
    When the app writes the bot lock message
    Then the message contains no name of a person, no computer name, and no computer id
    And the message contains no bot token and no participant data

  Scenario: The bot lock message goes to the host channel
    Given a mapped host channel
    When the app writes the bot lock message
    Then the app writes it in the host channel

  Scenario: A second app on the same computer cannot run the bot
    Given another Monsquaz Swap app on this computer runs the bot for the same data
    When the app tries to start the bot
    Then the app refuses to start the bot
    And the app tells the host to close the other app and choose Reconnect bot

  Scenario: A failed bot lock check in the backup folder stops the bot
    Given a running bot on this computer
    When the app cannot write the bot lock check in the backup folder
    Then the app stops the bot
    And the app shows the bot lock failure to the host

  Scenario: A failed bot lock check in Discord stops the bot after 3 minutes
    Given a running bot on this computer
    When the app cannot write the bot lock check in Discord for 3 minutes
    Then the app stops the bot
    And the app shows the bot lock failure to the host

  Scenario: The host deletes every backup
    Given a backup folder with backups for two events
    When the host types DELETE
    Then the app removes every backup and every backup file for every event
    And the app keeps the current event data
    And the app records the deletion in the audit log

  Scenario: The audit log records an override
    Given an event in the seed round
    When the host moves the seed deadline
    Then the audit entry names the actor and the time
    And the audit entry shows the old deadline and the new deadline
    And the audit entry has a reason

  Scenario: A bot outage is visible
    Given an online bot
    When the bot loses its gateway connection
    Then the app shows that the bot reconnects
    And the app counts the reconnect attempts
    And the app warns that offers and replies wait until the bot is back
    And the app reconnects with backoff

  Scenario: A DM sent during an outage is recovered
    Given a bot outage
    And a participant who sends a file to the bot during the outage
    When the bot reconnects
    Then the bot reads the DM channel after the last seen message
    And the app stores the file once
    And the app sends a receipt

  # R3 host #4: after joining closes, /swap join refuses everyone.
  Scenario: The outage note about /swap join is only for an open joining step
    Given a bot outage while the rounds run
    When the host asks the bot to post the note about /swap join
    Then the app refuses the post
    And the bot posts nothing in the channel
    When the outage happens while joining is open
    Then the bot posts the note one time

  Scenario: A message outside an active event gets one answer
    Given a person who is not in an active event
    And the person sent a file to the bot
    When the bot reads the same message a second time
    Then the bot answers the person one time

  Scenario: A failed audit entry leaves no partial change
    Given a host action that writes an audit entry
    When the app cannot record the audit entry
    Then the app refuses the action
    And the event data keeps its previous state
    And the app shows the host that the action did not happen and that the host can try again

  Scenario: A failed settings save keeps the old settings
    Given saved host settings
    When the app stops during a new settings save
    Then the app starts with the old settings after a restart
    And the app shows the host that the new settings were not saved

  Scenario: Many parts of the app open new event data at the same time
    Given a computer with no event data for the app
    When many parts of the app open the event data at the same time
    Then each part opens the event data without an error
    And the event data is ready for use

  Scenario: The app gives a next step when it cannot write its data folder
    Given the data folder is read-only or the disk is full
    When the app starts
    Then the app shows "Couldn't start" with an error code
    And the app tells the host to free disk space or to check the folder permissions

  Scenario: The app keeps the event after a restart
    Given an event in the event data
    When the host closes the app and opens it again
    Then the app shows the event
    And the app does not show an error

  Scenario: The setup review blocks an event that the bot cannot announce
    Given a bot that is not configured
    When the host opens the setup review
    Then the readiness check shows the bot as not connected
    And the app shows a link to connect the bot
    And Create event is not available
    And the app says to connect the bot before the event

  Scenario: The setup review blocks an event without a server and channels
    Given a configured bot
    And no server, announcement channel, or reveal channel
    When the host opens the setup review
    Then the readiness check shows the server and channels as not chosen
    And the app shows a link to choose the server and channels
    And Create event is not available
    And the app says to choose the server and both channels first

  Scenario: The first-run card follows the missing setup step
    Given a configured bot
    And no mapped server or channels
    When the host opens the first run
    Then the channel step shows an action
    And the primary action is "Choose the server and channels"
    And "Start setup" is not shown

  Scenario: The starter pack row is information, not a gate
    Given a setup where the host plans a starter pack
    When the host opens the setup review
    Then the readiness check shows the pack as a note
    And Create event is available
    And the reason for the primary action does not name the pack

  Scenario: A new event adds the pack after it is created
    Given a new event where the host plans a starter pack
    When the host opens the setup review
    Then the readiness check says that the pack arrives after the event exists
    And Create event is available

  Scenario: A new install shows the first-run guidance
    Given a new installation with no event
    When the host opens the app
    Then the app shows the three setup steps
    And the app shows one primary action for the next step

  Scenario: An event screen in a new install shows the create path
    Given a new installation with no event
    When the host opens an event screen
    Then the screen shows the path to create an event
    And the screen shows no error

  Scenario: The host searches the server for a person
    Given a saved bot connection
    When the host types two letters of a name
    Then the app searches the server members
    And the app stores no member list

  Scenario: A pasted account is not in the server
    Given a saved bot connection
    And a Discord account outside the server
    When the host checks the pasted account
    Then the app refuses and says the person must join the server

  Scenario: A restore loss DM gives the next step
    Given a restore that removed a skip, a turn, and an extension of a participant
    When the restore check finishes
    Then the DM to the participant gives one next step for each change
    And the DM names the deadline that is in effect now

  Scenario: The host deletes an event while people can still join
    Given an event with Round 1 open and fewer than 2 seeds
    When the host confirms the delete
    Then the app deletes the event and its seeds
    And the app keeps every other event

  # R9-6: a delete leaves no track code in the restore state or the file order.
  Scenario: The delete removes the event from the restore state
    Given restore state and file source times that name the event
    When the app deletes the event
    Then the restore state names no track of the event
    And the app removes the file source times of the event

  Scenario: The runbook states the auto-skip opt-in honestly
    Given an event in which the host turned on auto-skip with a grace of 4 hours
    When the host exports the runbook
    Then the runbook says that the bot skips a missed turn 4 hours after its deadline
    And the runbook has no step that names a control that does not exist
