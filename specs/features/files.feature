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

  @pending
  Scenario: A format change is refused
    Given a track whose current format is IT
    When a participant submits an XM file
    Then the app rejects the format change
    And the bot explains that the original format must stay
    And the host can change the event rule for future events

  @pending
  Scenario: The pack check reports an unknown sample
    Given a starter pack with known sample hashes
    When a seed contains an unknown sample
    Then the pack report flags the sample
    And the app does not reject the seed automatically
    And the host can accept the seed
    And the host can reject the seed with a reason

  @pending
  Scenario: Added instruments and altered pack samples are allowed
    Given a seed that adds an instrument
    And a seed that slightly alters a pack sample
    When the app runs the pack check
    Then the report marks both seeds for review
    And the app does not reject either seed for that reason

  @pending
  Scenario: An oversized file uses the fallback
    Given a file larger than the 20 MiB cap
    When a participant submits the file
    Then the bot refuses the attachment
    And the bot offers a link download or a host import
    And the app records which fallback the host used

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

  @pending
  Scenario: The bot downloads an external link
    Given a participant who provides an allowed external link
    When the bot can download the file
    Then the app stores the bytes and the hash
    And the app uses the stored bytes for delivery
    When the bot cannot download the file
    Then the host can import the file manually
    And the app records the source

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

  @pending
  Scenario: The app names what is lost without the audio tool
    Given no openmpt123 is available
    When the host opens the preview
    Then the app states that the preview needs the audio tool
    And the app states that the A/B audio check is unverified

  Scenario: A starter pack that is too large names its size and the limit
    Given a draft event with a starter pack
    When the host adds a pack that is too large for the file size limit
    Then the app refuses the pack
    And the app names the file size and the limit
    And the app tells the host to choose a smaller file

  Scenario: A starter pack of the wrong kind names the accepted kinds
    Given a draft event with a starter pack
    When the host adds a file that the pack type does not take
    Then the app refuses the pack
    And the app names the kinds that the pack type accepts

  Scenario: A template pack zip needs one module
    Given a draft event with a module template and samples pack
    When the host adds a zip with no module
    Then the app refuses the pack
    And the app names the missing module and the module kinds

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

  Scenario: A no-pack event refuses a pack
    Given a draft event that takes no pack
    When the host adds a pack
    Then the app refuses the pack
    And the app tells the host where to change the pack type

  Scenario: An empty pack file is refused
    Given a draft event with a starter pack
    When the host adds an empty file
    Then the app refuses the pack
    And the app tells the host to choose a file with content

  @pending
  Scenario: An unreadable pack zip is refused
    Given a draft event with a starter pack
    When the host adds a zip that the app cannot open
    Then the app refuses the pack
    And the app tells the host to choose the file again

  Scenario: The pack picker offers a zip and one module for a template pack
    Given a draft event with a module template and samples pack
    When the host opens the pack picker
    Then the picker offers a zip and one module
    And the picker offers no other kind

  Scenario: The pack picker offers one zip for a samples-only pack
    Given a draft event with a samples-only pack
    When the host opens the pack picker
    Then the picker offers a zip
    And the picker offers no other kind

  Scenario: The pack picker offers a module and an audio track for a reference pack
    Given a draft event with a reference-track pack
    When the host opens the pack picker
    Then the picker offers one module and one audio track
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

  @pending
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
