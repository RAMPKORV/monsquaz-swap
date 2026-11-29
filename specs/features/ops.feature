@v1 @ops
Feature: Host operations and recovery
  A non-technical host can run an event.
  The bot and the local data survive normal failures.

  @pending
  Scenario: The host completes the setup wizard
    Given a new installation
    When the host completes the setup wizard
    Then the app validates the bot token
    And the app shows the bot identity
    And the host invites the bot to the server
    And the host maps the channels
    And the bot sends a test direct message to the bot owner
    And the app creates a sample event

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
    And the app refuses the same channel twice
    And the app refuses a channel that the bot cannot see

  Scenario: The host sends the test message to a server member
    Given a saved bot connection with the server members intent on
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

  Scenario: The host can copy the invite link for a server manager
    Given a valid bot token
    And the bot is in no server
    Then the app shows the invite link and a copy button
    And the app shows the copy route again after one minute

  Scenario: The app warns about a private channel before the save
    Given a valid bot token and a guild
    When the host selects a private channel
    Then the app shows the Discord permission path for the bot before the save

  Scenario: The host tries the save again after a permission fix
    Given a channel where the everyone role cannot view the channel
    And no bot role or bot member is allowed to view the channel
    When the host saves the bot connection
    Then the app refuses the save and names the missing permission and the channel
    And the app shows Check again
    When the host fixes the permission in Discord and selects Check again
    Then the app saves the connection

  Scenario: The private-thread fallback needs private threads in the announcement channel
    Given the private-thread fallback is on
    When the bot cannot make private threads in the announcement channel
    Then the app refuses the save and names the missing thread permission
    When the announcement channel is a Discord announcement channel
    Then the app refuses the save and tells the host that private threads work only in text channels

  Scenario: The app checks a pasted token straight away
    Given the setup dialog for a new bot
    When the host pastes a bot token
    Then the app validates the token
    And the app shows the bot identity
    And the app shows no validate button

  Scenario: The app names a value that is not the bot token
    Given the setup dialog for a new bot
    When the host pastes the client secret, the public key, or the application id
    Then the app names the pasted value
    And the app tells the host where to find the bot token
    And the app does not send the value to Discord

  Scenario: The code grant setting stops the invite
    Given a bot with Requires OAuth2 Code Grant on
    When the host pastes the bot token
    Then the app stops before the invite
    And the app links to the Bot page
    When the host turns off the setting and selects Check the Bot page again
    Then the app shows the invite

  Scenario: The app builds the invite for the bot
    Given a valid bot token
    When the app makes the invite
    Then the invite names the application id of the bot
    And the invite asks for the bot scope and the applications.commands scope
    And the invite asks for only the permissions that the bot uses

  Scenario: The app finds the server without a refresh
    Given a valid bot token
    And the bot is in no server
    When a server manager adds the bot to one server from the copied invite link
    Then the app finds the server while the setup dialog stays open
    And the app selects the only server

  Scenario: The app stops and slows the server search
    Given a valid bot token
    And the bot is in no server
    When Discord refuses a server search
    Then the app tells the host that Discord is busy
    And the app waits longer before the next search
    When the app finds a server
    Then the app stops the server search

  Scenario: The host changes the server or channels without the token
    Given a saved bot connection
    When the host selects Change server or channels
    Then the app reads the servers with the stored token
    And the app does not ask for the token again

  Scenario: The test message goes to the bot owner without the intent
    Given a saved bot connection with the server members intent off
    When the host opens the bot connection
    Then the app offers the test message to the bot owner
    And the app does not show the member picker
    And the app links to the Bot page to turn on the intent

  Scenario: A refused save does not store the token
    Given a bot connection that the app refuses to save
    When the host saves the bot connection
    Then the app does not store the token
    And the connection stays unconfigured

  Scenario: An error message does not contain the token
    Given a bot token that Discord refuses
    When the app checks the token
    Then the error message does not contain the token

  Scenario: The saved connection leads to the event setup
    Given a new bot connection
    When the host saves the bot connection
    Then the app tells the host that the bot posts nothing until an event opens
    And the app shows the event setup as the next step
    And the app marks the test message as optional

  Scenario: The bot registers the guild command
    Given a valid bot token and a guild
    When the bot connects to Discord
    Then the app registers the swap command in that guild
    And the command contains the participant subcommands
    And the app reports the bot as online after Discord sends ready

  @pending
  Scenario: Closing the window keeps the bot online
    Given an app with an online bot
    When the host closes the window
    Then the app stays in the tray
    And the bot stays online
    When the host chooses Quit
    Then the app stops the bot
    And the app closes the database

  @pending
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

  @pending
  Scenario: The host restarts during an active event
    Given an active event with committed assignments
    When the host closes the app and starts it again
    Then the event state and the seen ledger are unchanged
    And the outbox contains every unacknowledged effect
    And the app retries each unacknowledged effect
    And the app never loses a committed effect

  @pending
  Scenario: A failed command does not change state
    Given a command that changes an assignment and enqueues an effect
    When the command fails before it commits
    Then the assignment keeps its previous state
    And the outbox contains no effect for the failed command

  Scenario: The audit log shows the offer reason
    Given an async offer with a re-offer reason
    When the host opens the audit log
    Then the app shows the reason
    And the CSV export contains the reason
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
    And the app says that a participant can receive a track again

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

  @pending
  Scenario: The audit log records an override
    Given an active event
    When the host reassigns a track with a reason
    Then the audit log records the actor, time, before state, after state, and reason
    And the log entry cannot be edited
    And the host can export the log

  @pending
  Scenario: A bot outage is visible
    Given an online bot
    When the bot loses its gateway connection
    Then the app shows the bot as offline
    And the app shows the last successful connection time
    And the app warns that commands and offers are paused
    And the app reconnects with backoff

  Scenario: A DM sent during an outage is recovered
    Given a bot outage
    And a participant who sends a file to the bot during the outage
    When the bot reconnects
    Then the bot reads the DM channel after the last seen message
    And the app stores the file once
    And the app sends a receipt

  @pending
  Scenario: The host runs a dry run
    Given a draft event
    When the host starts a dry run
    Then the app uses fake participants and a fake clock
    And the app does not contact Discord
    And the app injects one late submission and one skip
    And the app reports the result

  @pending
  Scenario: The event library keeps a past event
    Given a completed event
    When the host opens the event library
    Then the host can open the archive
    And the host can clone the settings into a new event
    And the host can export the event bundle

  Scenario: A message outside an active event gets one answer
    Given a person who is not in an active event
    And the person sent a file to the bot
    When the bot reads the same message a second time
    Then the bot answers the person one time
