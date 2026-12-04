@v1 @files
Feature: Files, packs, and metadata
  The app must accept only allowed files.
  The app must not trust a file name or its metadata.

  Scenario: The track format blocks a forbidden type
    Given an event whose track format is IT
    When a participant submits an executable file
    Then the app rejects the file
    And the bot names the track format
    And the app does not store the file as a track version

  Scenario: A seed in another format is refused with the track format
    Given an event whose track format is IT
    When a participant sends an XM seed
    Then the app rejects the seed
    And the bot tells the participant to send an IT file
    And the app does not store the seed

  Scenario: A format change is refused
    Given a track whose current format is IT
    When the holder submits an XM file
    Then the app rejects the format change
    And the bot tells the holder to keep the IT format

  # D-121 amendment, R3 M1: the next holder edits the stored file.
  Scenario: A submitted turn cannot take a newer file after the track goes on
    Given a participant who submitted a file for a turn
    And a later turn gives the same track to another participant
    When the first participant sends a newer file
    Then the app does not store the file
    And the next holder keeps the track
    And the bot states that the turn went on and the file before counts

  Scenario: A corrupt file is rejected
    Given a truncated module file
    When a participant submits the file
    Then the app rejects the file with a clear reason
    And the app lets the participant replace the file before the deadline
    And the app stays responsive

  Scenario: Metadata is scrubbed and checked
    Given a module with a song message and sample names
    When the app prepares the file for delivery
    Then the app removes the message and the names where safe
    And the app renders the original and the scrubbed file
    And the app accepts the scrub only when the audio matches
    And the app keeps the untouched original in the host vault

  Scenario: The bot downloads an external link
    Given a participant who sends a direct https file link in a DM instead of an attachment
    When the bot downloads the file
    Then the app checks the file like an attachment
    And the app stores the bytes and the hash
    And no message to a participant holds the link
    And the audit log records the link host and not the full link

  Scenario: A link can carry a seed
    Given an event with an open Round 1
    And a member who sends a direct https link to a seed file
    When the bot downloads the file
    Then the member joins with that seed

  Scenario: The bot refuses a link that is not https
    Given a participant with a claimed track
    When the participant sends an http link
    Then the bot stores no file
    And the bot tells the participant to send an https link or attach the file

  Scenario: The bot refuses a Discord file link
    Given a participant with a claimed track
    When the participant sends a Discord file link
    Then the bot stores no file
    And the bot tells the participant to attach the file

  Scenario: The bot refuses a link to a private address
    Given a participant with a claimed track
    When the participant sends a link to a private network address
    Then the bot does not connect to that address
    And the bot stores no file
    And the bot tells the participant to send a public link or attach the file

  Scenario: The bot refuses a link with too many redirects
    Given a participant with a claimed track
    When the link redirects more than 3 times
    Then the bot stores no file
    And the bot tells the participant to send the direct download link

  Scenario: The bot refuses a link file over the event limit
    Given a participant with a claimed track
    When the linked file is larger than the event file limit
    Then the bot stops the download at the limit
    And the bot stores no file
    And the bot names the limit

  Scenario: The bot refuses a link that opens a web page
    Given a participant with a claimed track
    When the link opens a login page or another web page
    Then the bot stores no file
    And the bot tells the participant to send a direct download link

  Scenario: A stored file has a stable identity
    Given a stored file
    Then the app records its hash, size, extension, and storage path
    And the app gives the UI an opaque file ID
    And the UI never receives the absolute path

  Scenario: The host previews a module
    Given a stored module file
    When the host opens the preview
    Then the app renders a short preview
    And the preview does not change the stored file
    And the preview is not sent to participants

  Scenario: Audio tags are removed before delivery
    Given a WAV, FLAC, or MP3 seed with artist and title tags
    When the app prepares the file for delivery
    Then the app removes every tag from the file
    And the audio data in the delivered file is the same as in the original
    And the app records the removed tag types for the host
    And the app keeps the untouched original in the host vault

  Scenario: An Ogg file is refused
    Given an event that allows the .ogg extension
    When a participant sends an Ogg file
    Then the app rejects the file
    And the bot tells the participant to send WAV, FLAC, or MP3
    And the app does not store the file as a track version

  Scenario: A zip seed or edit is refused
    Given an event whose saved allowlist contains the .zip extension
    When a participant sends a zip file as a seed or an edit
    Then the app rejects the file
    And the bot tells the participant to send the module file itself
    And the app does not store the file as a track version

  Scenario: An audio file with an unknown layout is refused
    Given an audio seed with text between the audio frames
    When the app prepares the file for delivery
    Then the app rejects the file
    And the app does not deliver the file

  Scenario: The bot starts without the audio tool
    Given a clean install with no openmpt123 next to the app or on PATH
    When the host starts the bot
    Then the bot connects to Discord
    And the app delivers modules
    And the app marks the A/B audio check as unverified
    And the app states that the audio preview is off

  Scenario: The bundled audio tool wins over PATH
    Given the app ships openmpt123
    And PATH has another openmpt123
    When the app finds the audio tool
    Then the app uses the bundled copy
    And the app states that the copy is bundled

  Scenario: The app names what is lost without the audio tool
    Given no openmpt123 is available
    When the host reads the audio status
    Then the app states that the preview needs the audio tool
    And the app states that the A/B audio check is unverified

  Scenario: A starter pack that is too large names its size and the limit
    Given a draft event with a starter pack
    When the host adds a pack that is too large for the file size limit
    Then the app refuses the pack
    And the app names the file size and the limit
    And the app tells the host to choose a smaller file

  Scenario: A starter pack of the wrong kind names the accepted kinds
    Given a draft event
    When the host adds a file that cannot be a starter pack
    Then the app refuses the pack
    And the app names the kinds that a starter pack can be

  Scenario: A template pack zip holds one module format
    Given a draft event with a module template and samples pack
    When the host adds a zip with two module formats
    Then the app refuses the pack
    And the app names both module formats
    And the app tells the host to keep one format

  Scenario: The pack stays locked after the seed round opens
    Given a draft event with a stored pack and an open seed round
    When the host adds another pack
    Then the app refuses the pack
    And the app names the lock time
    And the app states that the event keeps its pack

  Scenario: An empty pack file is refused
    Given a draft event with a starter pack
    When the host adds an empty file
    Then the app refuses the pack
    And the app tells the host to choose a file with content

  Scenario: An unreadable pack zip is refused
    Given a draft event
    When the host adds a zip that the app cannot open
    Then the app refuses the pack
    And the app stores no pack
    And the app tells the host to choose the file again

  Scenario: The pack picker offers every starter pack kind
    Given a draft event
    When the host opens the pack picker
    Then the picker offers a module, a zip, and one audio file
    And the picker offers no other kind

  Scenario: The host adds a file for a participant
    Given a participant holds a claimed track
    And the participant cannot send the edited file through Discord
    When the host chooses the participant's file
    Then the app runs the same intake as a participant submission
    And the app records the file as the submission of the participant
    And the pair stays seen
    And the app sends one short direct message to the participant
    And the app writes one audit entry with the real time

  # D-108: names survive the handoff, and a real module still plays.

  Scenario: The scrub keeps the sample names and the instrument names
    Given a starter pack with a sample that has the name "Trumpet"
    And a participant who sends a file that holds that sample
    When the next participant receives the file
    Then the sample has the name "Trumpet"

  Scenario: The scrub blanks a name that holds the sender's own name
    Given a participant with the display name "Hana" and the Discord handle "hana_k"
    And a file with the sample names "Trumpet" and "hana_vox"
    When the app prepares the file for delivery
    Then the sample "Trumpet" keeps its name
    And the sample "hana_vox" has no name
    And the audio of the file does not change

  Scenario: A file from a real tracker plays the same after the scrub
    Given a module that a tracker saved in the IT format or the XM format
    When the app prepares the file for delivery
    Then the delivered file sounds the same as the original
    And the length of each sample does not change

  Scenario: The pack message tells a person to keep their name out of the file
    Given a seed round with a starter pack
    When the bot sends the pack message
    Then the message says that the next person can read the sample names
    And the message tells the person not to write their name in the file

  # D-122 amends D-121: the same answer as a file, and no download.
  Scenario: The bot answers a link from a person who cannot send a file now
    Given a started event after Round 1 closed
    When a member with no open turn sends a link alone in a DM
    Then the bot does not download the link
    And the bot sends the answer that it sends for an attached file

  Scenario: The bot says that it downloads a link
    Given a participant with a claimed track
    When the participant sends a link alone in a DM
    Then the bot sends a short message that it downloads the file
    And the bot sends this message before the receipt

  Scenario: A slow link does not hold the person's buttons
    Given a participant with a claimed track
    And the server of the link answers slowly
    When the participant sends the link and then presses a button
    Then the bot answers the button before the download ends
    And the bot stores the file when the download ends

  # R8: a file version follows the send time of its message.
  Scenario: An older link cannot replace a newer attachment
    Given a participant with a claimed track
    When an older link finishes after a newer attachment
    Then the bot keeps the newer file

  Scenario: An older link cannot replace a newer host file
    Given a participant with a claimed track
    And the host added a newer file for the participant
    When an older link finishes
    Then the bot keeps the host file

  # R11: a host add with no received message still blocks an older link.
  Scenario: An unprimed host add blocks an older link
    Given a participant with a claimed track
    And the host added a file before the bot read any message
    When an older link finishes
    Then the bot keeps the host file

  # R10-1: a host clock that is behind Discord cannot let a received link
  # replace the host file.
  Scenario: A link received before a host add cannot replace the host file
    Given a participant with a claimed track
    And the bot received a link before the host added a file
    When the link download finishes after the host add
    Then the bot keeps the host file

  # R10-1: a host clock that is ahead of Discord does not reject a newer link.
  Scenario: A newer link after a host add is not rejected
    Given a participant with a claimed track
    And the host added a file with a clock ahead of Discord
    When the participant sends a newer link
    Then the bot stores the newer link

  # R11: a host add that commits during preparation blocks an older
  # attachment.
  Scenario: A host add during preparation blocks an older attachment
    Given a participant with a claimed track
    And the host adds a file while the participant file is prepared
    When the bot stores the participant file
    Then the bot keeps the host file

  Scenario: A submitted link before the deadline stores a newer version
    Given a participant whose turn is submitted and whose track waits
    When the participant sends a link before the deadline
    Then the bot stores the newer file

  Scenario: A submitted link after the deadline is not downloaded
    Given a participant whose submitted turn passed its deadline
    When the participant sends a link
    Then the bot does not download the link
    And the bot sends the answer that it sends for an attached file

  # R6 participant M4/D-125: a thread link takes the same path as a DM link.
  Scenario: A thread link downloads off the serial queue
    Given a participant with a claimed track and a private thread
    When the participant sends a link in the thread
    Then the link downloads outside the person's serial queue
    And Claim and Extend never wait behind the download

  Scenario: A file after a turn ended names the turn
    Given a participant whose claimed turn the bot skipped after the grace
    When the participant sends a file
    Then the bot does not store the file
    And the bot says that the turn ended
    And the bot does not say that the person has no active track

  Scenario: The bot refuses a link file of a type that the event does not take
    Given a participant with a claimed track
    When the link downloads a file that is not a track file
    Then the bot stores no file
    And the bot names the formats that the event takes
    And the bot does not say that the link is a web page

  Scenario: A refusal names only what the event takes
    Given an event that takes only IT files
    When a participant sends an Ogg file
    Then the bot refuses the file
    And the bot tells the participant to send an IT file

  Scenario: A storage failure on an edit does not blame the settings
    Given a participant with a claimed track
    When the app cannot store the file because of a disk error
    Then the bot tells the participant to send the file again later
    And the bot does not say that the event settings blocked the file
