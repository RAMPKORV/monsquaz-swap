@v1 @ops
Feature: Handover sheet
  The host can save every track, round, holder, status, deadline, and file hash.
  An offline copy rebuilds the event.

  Scenario: The host saves the sheet with a committed schedule
    Given an event has five seeds and a committed schedule
    When the host saves the handover sheet
    Then the sheet has one row for each track and exchange round
    And every planned cell names its planned holder
    And the header names the event, the mode, the schedule version, and the export time

  Scenario: The host saves the sheet during the event
    Given a round is open with a claimed track
    When the holder submits a file
    Then the sheet row names the holder and the status submitted
    And the file hash equals the hash of the delivered file
    And the version count equals the delivered file version

  Scenario: A gap and a fill-in are explicit rows
    Given the schedule has an empty cell
    And another person takes a stranded cell
    When the host saves the sheet
    Then the empty cell is a row with the status gap and no holder
    And the stranded cell is a row with a fill-in mark

  Scenario: The sheet uses the same columns in two locales
    Given the host uses two different computer locales
    When the host saves the sheet as a CSV file in each locale
    Then every row uses the same column order
    And every deadline is a UTC time
    And each value is the same in both locales

  Scenario: The printable page has no script
    When the host saves the sheet as a printable page
    Then the page has a print stylesheet
    And the page has no script
    And the page repeats the table header on each printed page

  # D-102: the host-only change summary of one delivered version.

  Scenario: The host sees what one edit changed
    Given a track whose editor added a sample and two patterns
    When the host saves the handover sheet as a CSV file
    Then the row of that turn says "1 sample added · 2 more patterns"
    And the row names the new sample

  Scenario: A format without a sample read still reports its counts
    Given an S3M track whose editor added two patterns
    When the host saves the handover sheet as a CSV file
    Then the row of that turn says "2 more patterns"
    And the row has no sample change

  Scenario: A file that the bot could not measure shows no number
    Given a delivered file that the bot could not measure
    When the host saves the handover sheet as a CSV file
    Then the row of that file says "not measured"
    And the row has no length

  Scenario: A file that the bot could not fully measure shows only what it measured
    Given the app runs without the openmpt123 sidecar
    When a participant delivers a MOD file
    Then the summary has the samples of the file
    And the summary has no length

  Scenario: The change summary never reaches a participant
    Given a track with a change summary
    When the bot sends any message to a participant
    Then the message has no change summary and no new name

  Scenario: The reveal page shows what each edit changed
    Given a revealed track with three versions
    When the host opens the reveal page with the names visible
    Then each version shows its length and its change
    And each version lists its new names

  Scenario: The stream-safe reveal page shows no new name
    Given the reveal page with the names hidden
    Then no version lists a new name

  Scenario: The album credits say what each version changed
    Given a published reveal
    When the host exports the album ZIP
    Then credits.json has the length and the change of each edit version

  Scenario: A queue handover sheet uses Step rows
    Given a queue event with a seed row and one open turn
    When the host saves the handover sheet
    Then the first column says "Step 1" for the turn
    And the seed row says "seed"
    And the sheet marks a late file late
