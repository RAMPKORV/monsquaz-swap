@v1 @files
Feature: Files, packs, and metadata
  The app must accept only allowed files.
  The app must not trust a file name or its metadata.

  Scenario: The template starter file sets the track format
    Given a draft event whose starter pack type is module template
    When the host adds an IT template as the starter pack
    Then the track format of the event is IT
    And the app shows the track format to the host

  Scenario: A starter pack without a module file is refused
    Given a draft event whose starter pack type is module template
    When the host adds a starter pack without a module file
    Then the app refuses the starter pack
    And the app tells the host to add one module file
    And the track format of the event does not change

  Scenario: A starter pack with templates in two formats is refused
    Given a draft event whose starter pack type is module template
    When the host adds a starter pack with an IT template and an XM template
    Then the app refuses the starter pack
    And the app names the two formats
    And the app tells the host to keep one format
    And the track format of the event does not change

  Scenario: A broken template is refused
    Given a draft event whose starter pack type is module template
    When the host adds a template with a module extension and no module data
    Then the app refuses the starter pack
    And the app tells the host to export the template again from the tracker
    And the track format of the event does not change

  Scenario: Setup asks for one track format without a template
    Given the host sets up an event with a samples-only starter pack
    When the host opens the starter pack step
    Then setup asks for one track format
    And the default track format is IT
    And setup does not ask for file types
    And the seed formats choice is in a collapsed advanced section

  Scenario: A changed pack type keeps the template track format
    Given a draft event whose IT template set the track format
    When the host changes the starter pack type to samples only
    Then setup shows the track format as a choice with IT selected
    And the app tells the host that the old template is not part of the pack

  Scenario: Participant messages name the track format
    Given an event whose track format is IT
    When the bot sends the Round 1 post, a signup message, the help, and a claim message
    Then the Round 1 post names the IT format
    And the signup message names the IT format
    And the help names the IT format
    And the claim message names the IT format

  Scenario: An old event keeps its saved file types
    Given an event that was saved before the track format existed
    When the host opens the event and saves it with no change
    Then the event accepts the same file types as before, except zip
    And setup tells the host that zip files are no longer accepted for tracks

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

  @pending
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

  @pending
  Scenario: A stored file has a stable identity
    Given a stored file
    Then the app records its hash, size, extension, and storage path
    And the app gives the UI an opaque file ID
    And the UI never receives the absolute path

  @pending
  Scenario: The host previews a module
    Given a stored module file
    When the host opens the preview
    Then the app renders a short preview
    And the preview does not change the stored file
    And the preview is not sent to participants
